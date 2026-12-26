//! The file operations for macOS and Linux.
//!
//! Directory handles come from `cap-std`. The rename that never replaces and the sync of a
//! folder come from `rustix`. There is no `unsafe` here.

use crate::tree::{self, TreeRecord};
use crate::{
    FsError, HARD_MAX_DEPTH, MAX_LIST_ENTRIES, ObjectStat, RootMode, SANDBOX_MARKER,
    SANDBOX_MARKER_LINE, TreeLimits, TreeMeasure, TreeSnapshot, check_scope,
};
use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, DirBuilder, File, Metadata, OpenOptions};
use cap_std::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use rustix::fs::{AtFlags, Mode, OFlags, RenameFlags};
use spidercleaner_core::{
    FileIdentity, Fingerprint, MutationPermit, ObjectKind, RelPath, TreeSummary,
};
use std::ffi::{OsStr, OsString};
use std::io::{self, ErrorKind, Read, Write};
use std::ops::Deref;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// One opened root. Every operation stays below it.
#[derive(Debug)]
pub struct FsRoot {
    dir: Dir,
    identity: FileIdentity,
    mode: RootMode,
    base: PathBuf,
}

/// A folder of our own that holds its marker file. The only place where anything can be deleted.
#[derive(Debug)]
pub struct PrivateDir {
    dir: Dir,
    identity: FileIdentity,
    path: RelPath,
    mode: RootMode,
    marker: String,
}

/// A folder reached by walking: the start itself, or one opened on the way.
enum Walked<'a> {
    Start(&'a Dir),
    Opened(Dir),
}

impl Deref for Walked<'_> {
    type Target = Dir;
    fn deref(&self) -> &Dir {
        match self {
            Walked::Start(dir) => dir,
            Walked::Opened(dir) => dir,
        }
    }
}

fn map_io(op: &'static str, e: &io::Error) -> FsError {
    // What an open that must not follow says when the name is a link.
    if e.raw_os_error() == Some(rustix::io::Errno::LOOP.raw_os_error()) {
        return FsError::SymlinkInPath;
    }
    match e.kind() {
        ErrorKind::NotFound => FsError::NotFound,
        ErrorKind::AlreadyExists => FsError::AlreadyExists,
        ErrorKind::PermissionDenied => FsError::PermissionDenied,
        ErrorKind::NotADirectory => FsError::NotADirectory,
        ErrorKind::CrossesDevices => FsError::CrossVolume,
        ErrorKind::DirectoryNotEmpty => FsError::NotEmpty,
        ErrorKind::Unsupported => FsError::Unsupported,
        kind => FsError::Io { op, kind },
    }
}

fn invalid(op: &'static str) -> FsError {
    FsError::Io {
        op,
        kind: ErrorKind::InvalidInput,
    }
}

fn stat_of(meta: &Metadata) -> ObjectStat {
    let file_type = meta.file_type();
    let kind = if file_type.is_symlink() {
        ObjectKind::Symlink
    } else if file_type.is_dir() {
        ObjectKind::Directory
    } else if file_type.is_file() {
        ObjectKind::File
    } else {
        ObjectKind::Other
    };
    let is_file = kind == ObjectKind::File;
    ObjectStat {
        identity: FileIdentity {
            dev: meta.dev(),
            ino: meta.ino(),
        },
        kind,
        size: if is_file { meta.len() } else { 0 },
        mtime_ns: if is_file {
            meta.mtime()
                .saturating_mul(1_000_000_000)
                .saturating_add(meta.mtime_nsec())
        } else {
            0
        },
        nlink: meta.nlink(),
    }
}

/// The status of `name` in `dir`. The object itself, never what a link points to.
fn lstat(dir: &Dir, name: &OsStr) -> Result<ObjectStat, FsError> {
    dir.symlink_metadata(name)
        .map(|m| stat_of(&m))
        .map_err(|e| map_io("stat", &e))
}

fn dir_stat(dir: &Dir) -> Result<ObjectStat, FsError> {
    dir.dir_metadata()
        .map(|m| stat_of(&m))
        .map_err(|e| map_io("stat", &e))
}

/// Opens the folder `name` in `parent`: check, open without following, check again.
fn open_child_dir(parent: &Dir, name: &OsStr) -> Result<(Dir, ObjectStat), FsError> {
    let before = lstat(parent, name)?;
    match before.kind {
        ObjectKind::Directory => {}
        ObjectKind::Symlink => return Err(FsError::SymlinkInPath),
        ObjectKind::File | ObjectKind::Other => return Err(FsError::NotADirectory),
    }
    #[cfg(any(test, feature = "test-hooks"))]
    hooks::fire(hooks::Point::BetweenStatAndOpen);
    let dir = match parent.open_dir_nofollow(name) {
        Ok(dir) => dir,
        Err(e) => {
            // The name may have been swapped for a link since the check.
            if matches!(lstat(parent, name), Ok(now) if now.kind == ObjectKind::Symlink) {
                return Err(FsError::SymlinkInPath);
            }
            return Err(map_io("open_dir", &e));
        }
    };
    let opened = dir_stat(&dir)?;
    if opened.identity != before.identity || opened.kind != ObjectKind::Directory {
        return Err(FsError::IdentityChanged);
    }
    Ok((dir, opened))
}

/// Opens the folder `parts` below `start`, one name at a time.
fn walk<'a>(start: &'a Dir, parts: &[String]) -> Result<Walked<'a>, FsError> {
    let mut current = Walked::Start(start);
    for name in parts {
        let (next, _) = open_child_dir(&current, OsStr::new(name))?;
        current = Walked::Opened(next);
    }
    Ok(current)
}

/// The folder that holds the last name of `rel`, and that name. `None` for the empty path.
fn walk_to_parent<'a>(
    start: &'a Dir,
    rel: &'a RelPath,
) -> Result<Option<(Walked<'a>, &'a OsStr)>, FsError> {
    let Some((name, parents)) = rel.components().split_last() else {
        return Ok(None);
    };
    Ok(Some((walk(start, parents)?, OsStr::new(name))))
}

/// Flushes a folder's own entries to the disk. The handle is opened again for reading, because
/// a `cap-std` folder handle cannot be synced on Linux.
fn sync_dir(dir: &Dir) -> Result<(), FsError> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let fd = rustix::fs::openat(dir, ".", flags, Mode::empty())
        .map_err(|e| map_io("sync_dir", &io::Error::from(e)))?;
    rustix::fs::fsync(&fd).map_err(|e| map_io("sync_dir", &io::Error::from(e)))
}

/// Options for opening a file that is already there: never through a link, and never waiting
/// on a pipe that was put in its place.
fn existing_file_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.follow(FollowSymlinks::No);
    options.custom_flags(nonblock_flag());
    options
}

fn nonblock_flag() -> i32 {
    // The flag is a small positive number on every system. Zero (no flag) if it ever is not.
    i32::try_from(OFlags::NONBLOCK.bits()).unwrap_or(0)
}

fn is_regular(file: &File) -> Result<ObjectStat, FsError> {
    let stat = file
        .metadata()
        .map(|m| stat_of(&m))
        .map_err(|e| map_io("stat", &e))?;
    if stat.kind == ObjectKind::File {
        Ok(stat)
    } else {
        Err(invalid("open_file"))
    }
}

struct WalkState {
    records: Vec<TreeRecord>,
    entries: u64,
    bytes: u64,
    hard_linked_files: u64,
    other_kinds: u64,
}

/// Reads all names of a folder first, so that nothing is added to or taken from the folder
/// while its listing is still open.
fn names_of(dir: &Dir, limit: u64) -> Result<Vec<OsString>, FsError> {
    let mut names = Vec::new();
    for entry in dir.entries().map_err(|e| map_io("read_dir", &e))? {
        let entry = entry.map_err(|e| map_io("read_dir", &e))?;
        if names.len() as u64 >= limit {
            return Err(FsError::TooLarge);
        }
        names.push(entry.file_name());
    }
    Ok(names)
}

fn snapshot_below(
    dir: &Dir,
    dev: u64,
    prefix: &mut Vec<u8>,
    depth: u32,
    limits: TreeLimits,
    state: &mut WalkState,
) -> Result<(), FsError> {
    let left = limits.max_entries.saturating_sub(state.entries);
    // One more than what is left, so that a folder with too many entries is noticed.
    let names = names_of(dir, left.saturating_add(1))?;
    if names.is_empty() {
        return Ok(());
    }
    if depth > limits.max_depth.min(HARD_MAX_DEPTH) {
        return Err(FsError::TooLarge);
    }
    for name in names {
        // An entry that went away while we read means the folder is changing right now.
        let stat = lstat(dir, &name).map_err(|e| match e {
            FsError::NotFound => FsError::IdentityChanged,
            other => other,
        })?;
        state.entries += 1;
        if state.entries > limits.max_entries {
            return Err(FsError::TooLarge);
        }
        if stat.identity.dev != dev {
            return Err(FsError::CrossVolume);
        }
        match stat.kind {
            ObjectKind::File => {
                state.bytes = state.bytes.saturating_add(stat.size);
                if stat.nlink > 1 {
                    state.hard_linked_files += 1;
                }
            }
            ObjectKind::Other => state.other_kinds += 1,
            ObjectKind::Directory | ObjectKind::Symlink => {}
        }
        let keep = prefix.len();
        prefix.extend_from_slice(name.as_bytes());
        state.records.push(TreeRecord {
            path: prefix.clone(),
            kind: stat.kind,
            size: stat.size,
            mtime_ns: stat.mtime_ns,
            ino: stat.identity.ino,
        });
        if stat.kind == ObjectKind::Directory {
            let (child, opened) = open_child_dir(dir, &name)?;
            if opened.identity != stat.identity {
                return Err(FsError::IdentityChanged);
            }
            prefix.push(b'/');
            snapshot_below(&child, dev, prefix, depth + 1, limits, state)?;
        }
        prefix.truncate(keep);
    }
    Ok(())
}

fn snapshot(dir: &Dir, limits: TreeLimits) -> Result<(ObjectStat, TreeSnapshot), FsError> {
    let top = dir_stat(dir)?;
    let mut state = WalkState {
        records: Vec::new(),
        entries: 0,
        bytes: 0,
        hard_linked_files: 0,
        other_kinds: 0,
    };
    snapshot_below(
        dir,
        top.identity.dev,
        &mut Vec::new(),
        1,
        limits,
        &mut state,
    )?;
    let digest = tree::digest(&mut state.records);
    Ok((
        top,
        TreeSnapshot {
            summary: TreeSummary {
                digest,
                entries: state.entries,
                bytes: state.bytes,
            },
            hard_linked_files: state.hard_linked_files,
            other_kinds: state.other_kinds,
        },
    ))
}

/// The state of one measuring walk. There is one budget for the whole walk, so what the walk
/// reads and holds is bounded whatever the shape of the tree.
struct MeasureWalk {
    out: TreeMeasure,
    /// How many names may still be read from listings, over all folders together. A name
    /// counts when it is read, not when it is measured.
    left: u64,
    /// Set when a name was found with the budget used up. Nothing is read after that, in no
    /// folder.
    stopped: bool,
    /// The names that were read from listings so far. At most `max_entries` plus two: the look
    /// whether the top folder can be listed, and the one name that shows the budget is too
    /// small.
    names_read: u64,
}

/// Adds up what lies in `dir` and below, for display. The steps are those of `snapshot_below`:
/// names from an opened folder, the status of the object itself, a folder opened without
/// following and checked by identity. It keeps no record and never fails: whatever it cannot
/// count ends that branch and makes the answer incomplete.
///
/// Memory: the names of a level are not collected. Each name is looked at as it is read, and
/// only the names of the folders in it are kept until the listing is closed. Every kept name
/// was paid from the one budget, so all levels together hold at most `max_entries` names.
fn measure_below(dir: &Dir, dev: u64, depth: u32, limits: TreeLimits, walk: &mut MeasureWalk) {
    if walk.stopped {
        return;
    }
    let Ok(mut listing) = dir.entries() else {
        walk.out.complete = false;
        return;
    };
    // Too deep: the level is not read. One name is asked for and dropped, only to tell an
    // empty folder (which fits every limit, as for a snapshot) from one that holds something.
    if depth > limits.max_depth.min(HARD_MAX_DEPTH) {
        if listing.next().is_some() {
            walk.names_read += 1;
            walk.out.complete = false;
            if walk.left == 0 {
                walk.stopped = true;
            } else {
                walk.left -= 1;
            }
        }
        return;
    }
    // The folders of this level, entered after its listing is closed.
    let mut folders: Vec<(OsString, ObjectStat)> = Vec::new();
    for entry in listing {
        walk.names_read += 1;
        // One more name than the budget holds: the tree is larger than the limit. This name
        // is not counted, and reading ends here and everywhere.
        if walk.left == 0 {
            walk.out.complete = false;
            walk.stopped = true;
            return;
        }
        walk.left -= 1;
        // The listing broke: what it did not give is not known.
        let Ok(entry) = entry else {
            walk.out.complete = false;
            break;
        };
        let name = entry.file_name();
        drop(entry);
        // Gone since the listing, or not readable: left out.
        let Ok(stat) = lstat(dir, &name) else {
            walk.out.complete = false;
            continue;
        };
        // Something of another volume: not part of this tree's size.
        if stat.identity.dev != dev {
            walk.out.complete = false;
            continue;
        }
        walk.out.entries += 1;
        match stat.kind {
            ObjectKind::File => walk.out.bytes = walk.out.bytes.saturating_add(stat.size),
            // A link is one entry and is never followed.
            ObjectKind::Symlink | ObjectKind::Other => {}
            ObjectKind::Directory => folders.push((name, stat)),
        }
    }
    for (name, stat) in folders {
        if walk.stopped {
            return;
        }
        match open_child_dir(dir, &name) {
            Ok((child, opened)) if opened.identity == stat.identity => {
                measure_below(&child, dev, depth + 1, limits, walk);
            }
            // Closed, gone, or swapped for something else since the look.
            Ok(_) | Err(_) => walk.out.complete = false,
        }
    }
}

/// Measures the opened folder `dir`. Also says how many names the walk read from listings.
fn measure(dir: &Dir, limits: TreeLimits) -> Result<(TreeMeasure, u64), FsError> {
    let top = dir_stat(dir)?;
    let mut walk = MeasureWalk {
        out: TreeMeasure {
            bytes: 0,
            entries: 0,
            complete: true,
        },
        left: limits.max_entries,
        stopped: false,
        names_read: 0,
    };
    // A top folder that cannot be listed is an error, as it is for a snapshot. (Some systems
    // open a folder that may not be read and refuse only the listing.) One name is asked for.
    if let Some(first) = dir.entries().map_err(|e| map_io("read_dir", &e))?.next() {
        walk.names_read += 1;
        first.map_err(|e| map_io("read_dir", &e))?;
    }
    measure_below(dir, top.identity.dev, 1, limits, &mut walk);
    Ok((walk.out, walk.names_read))
}

/// Removes `name` in `parent` with everything below it. Follows nothing and stays on `dev`.
fn remove_entry(parent: &Dir, name: &OsStr, dev: u64, depth: u32) -> Result<(), FsError> {
    let stat = lstat(parent, name)?;
    if stat.kind != ObjectKind::Directory {
        return parent
            .remove_file(name)
            .map_err(|e| map_io("remove_file", &e));
    }
    if stat.identity.dev != dev {
        return Err(FsError::CrossVolume);
    }
    if depth > HARD_MAX_DEPTH {
        return Err(FsError::TooLarge);
    }
    {
        // A folder its owner may not read or write cannot be emptied. It is about to be
        // deleted, so its owner gets all rights on it: on the folder itself, never on what a
        // link points to. If that fails, the steps below say why.
        let _ = give_owner_all_rights(parent, name, stat.identity);
        let (dir, opened) = open_child_dir(parent, name)?;
        if opened.identity != stat.identity {
            return Err(FsError::IdentityChanged);
        }
        for child in names_of(&dir, u64::MAX)? {
            remove_entry(&dir, &child, dev, depth + 1)?;
        }
    }
    parent
        .remove_dir(name)
        .map_err(|e| map_io("remove_dir", &e))
}

/// Gives the owner of the folder `name` in `parent` all rights on it. On the folder itself,
/// never on what a link points to.
///
/// macOS changes the rights of a name without following a link in one call.
#[cfg(target_vendor = "apple")]
fn give_owner_all_rights(parent: &Dir, name: &OsStr, _expect: FileIdentity) -> Result<(), FsError> {
    rustix::fs::chmodat(parent, name, Mode::RWXU, AtFlags::SYMLINK_NOFOLLOW)
        .map_err(|e| map_io("chmod", &io::Error::from(e)))
}

/// Linux has no such call: `fchmodat` with "do not follow" is refused there before it reaches
/// the system. So the folder is opened first, as a handle that stands for the folder and
/// nothing else (`O_PATH`: it needs no right on the folder and never follows a link). The
/// handle must be the folder `expect`. Then the rights are changed through the handle. A
/// handle of this kind takes no `fchmod`, so the change goes by the handle's own entry in
/// `/proc/self/fd`, which the system resolves to the opened folder and to nothing else. That
/// place must really be the system's process table, or nothing is changed.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn give_owner_all_rights(parent: &Dir, name: &OsStr, expect: FileIdentity) -> Result<(), FsError> {
    use std::os::fd::AsRawFd;
    let err = |e: rustix::io::Errno| map_io("chmod", &io::Error::from(e));
    let flags = OFlags::PATH | OFlags::NOFOLLOW | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let handle = rustix::fs::openat(parent, name, flags, Mode::empty()).map_err(err)?;
    let stat = rustix::fs::fstat(&handle).map_err(err)?;
    if (stat.st_dev, stat.st_ino) != (expect.dev, expect.ino) {
        return Err(FsError::IdentityChanged);
    }
    let mode = Mode::from_raw_mode(stat.st_mode);
    if mode.contains(Mode::RWXU) {
        return Ok(());
    }
    let table = rustix::fs::open(
        "/proc/self/fd",
        OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(err)?;
    if rustix::fs::fstatfs(&table).map_err(err)?.f_type != rustix::fs::PROC_SUPER_MAGIC {
        return Err(FsError::Unsupported);
    }
    let entry = handle.as_raw_fd().to_string();
    // No "do not follow" here: the entry is the system's own pointer to the opened folder.
    rustix::fs::chmodat(&table, entry, mode | Mode::RWXU, AtFlags::empty()).map_err(err)
}

/// Any other Unix: nothing is changed, and the steps after it say why a folder cannot be
/// emptied.
#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn give_owner_all_rights(_: &Dir, _: &OsStr, _: FileIdentity) -> Result<(), FsError> {
    let _ = AtFlags::empty();
    Err(FsError::Unsupported)
}

fn read_marker_line(dir: &Dir, marker: &str) -> Result<Option<String>, FsError> {
    let name = OsStr::new(marker);
    match lstat(dir, name) {
        Ok(stat) if stat.kind == ObjectKind::File => {}
        Ok(_) | Err(FsError::NotFound) => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut options = existing_file_options();
    options.read(true);
    let file = dir
        .open_with(name, &options)
        .map_err(|e| map_io("open_file", &e))?;
    is_regular(&file)?;
    let mut bytes = Vec::new();
    file.take(256)
        .read_to_end(&mut bytes)
        .map_err(|e| map_io("read_file", &e))?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.lines().next().map(str::to_owned))
}

impl FsRoot {
    /// Makes `empty_dir` a test sandbox: writes the marker file and opens it. The folder must
    /// exist and be empty.
    ///
    /// It writes, so it takes a permit like every other change, and only a sandbox permit:
    /// `PermitMismatch` for a real-roots permit. A release build that works on real folders can
    /// therefore not turn one of them into a "sandbox".
    pub fn create_sandbox(empty_dir: &Path, permit: &MutationPermit) -> Result<FsRoot, FsError> {
        check_scope(RootMode::Sandbox, permit.scope())?;
        let dir = Dir::open_ambient_dir(empty_dir, ambient_authority())
            .map_err(|e| map_io("open_root", &e))?;
        if !names_of(&dir, 1).is_ok_and(|names| names.is_empty()) {
            return Err(FsError::AlreadyExists);
        }
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        let mut file = dir
            .open_with(SANDBOX_MARKER, &options)
            .map_err(|e| map_io("write_marker", &e))?;
        file.write_all(format!("{SANDBOX_MARKER_LINE}\n").as_bytes())
            .and_then(|()| file.sync_all())
            .map_err(|e| map_io("write_marker", &e))?;
        sync_dir(&dir)?;
        Self::from_dir(dir, empty_dir)
    }

    /// Opens a folder as a test sandbox. `NotASandbox` unless it holds the marker file: a regular
    /// file, not a link, whose first line is the marker line.
    pub fn open_sandbox(dir: &Path) -> Result<FsRoot, FsError> {
        let handle =
            Dir::open_ambient_dir(dir, ambient_authority()).map_err(|e| map_io("open_root", &e))?;
        Self::from_dir(handle, dir)
    }

    /// Opens a real folder of the system as a root: the user's home folder, or a folder that
    /// holds applications. **Release builds only**, and only with a `RealRoots` permit, which a
    /// release build gets only under the released identifier. A debug build cannot name this
    /// function.
    ///
    /// `dir` must be an absolute path whose last name is a folder and not a link. Names before
    /// the last one are resolved by the system, as they are for every program. Everything below
    /// the opened folder is then reached by handle, as in a sandbox.
    #[cfg(not(debug_assertions))]
    pub fn open_real(dir: &Path, permit: &MutationPermit) -> Result<FsRoot, FsError> {
        check_scope(RootMode::Real, permit.scope())?;
        if !dir.is_absolute() {
            return Err(invalid("open_root"));
        }
        let before = std::fs::symlink_metadata(dir).map_err(|e| map_io("open_root", &e))?;
        if before.file_type().is_symlink() {
            return Err(FsError::SymlinkInPath);
        }
        if !before.is_dir() {
            return Err(FsError::NotADirectory);
        }
        let handle =
            Dir::open_ambient_dir(dir, ambient_authority()).map_err(|e| map_io("open_root", &e))?;
        let identity = dir_stat(&handle)?.identity;
        {
            use std::os::unix::fs::MetadataExt as _;
            if (before.dev(), before.ino()) != (identity.dev, identity.ino) {
                return Err(FsError::IdentityChanged);
            }
        }
        Ok(FsRoot {
            dir: handle,
            identity,
            mode: RootMode::Real,
            base: dir.to_path_buf(),
        })
    }

    fn from_dir(dir: Dir, base: &Path) -> Result<FsRoot, FsError> {
        if read_marker_line(&dir, SANDBOX_MARKER)?.as_deref() != Some(SANDBOX_MARKER_LINE) {
            return Err(FsError::NotASandbox);
        }
        let identity = dir_stat(&dir)?.identity;
        Ok(FsRoot {
            dir,
            identity,
            mode: RootMode::Sandbox,
            base: base.to_path_buf(),
        })
    }

    pub fn mode(&self) -> RootMode {
        self.mode
    }

    pub fn identity(&self) -> FileIdentity {
        self.identity
    }

    /// The path as a person would write it. For messages and the database only: no operation
    /// takes it.
    pub fn display_path(&self, rel: &RelPath) -> PathBuf {
        let mut path = self.base.clone();
        path.extend(rel.components());
        path
    }

    // ---- reading: no permit ----

    /// What the object is. The object itself, never what a link points to.
    pub fn stat(&self, rel: &RelPath) -> Result<ObjectStat, FsError> {
        match walk_to_parent(&self.dir, rel)? {
            None => dir_stat(&self.dir),
            Some((parent, name)) => lstat(&parent, name),
        }
    }

    /// The user ID that owns the object. The object itself, never what a link points to. An
    /// adapter uses it to tell an application of the user from one that belongs to root.
    pub fn owner_uid(&self, rel: &RelPath) -> Result<u32, FsError> {
        let meta = match walk_to_parent(&self.dir, rel)? {
            None => self.dir.dir_metadata(),
            Some((parent, name)) => parent.symlink_metadata(name),
        };
        meta.map(|m| m.uid()).map_err(|e| map_io("stat", &e))
    }

    /// The identities of the root and of every name on the way, the last one included. One more
    /// than the path has names. Used to see whether a path passes through a folder that must be
    /// left out, whatever that folder is called.
    pub fn identities_on_path(&self, rel: &RelPath) -> Result<Vec<FileIdentity>, FsError> {
        let mut out = vec![self.identity];
        let Some((last, parents)) = rel.components().split_last() else {
            return Ok(out);
        };
        let mut current = Walked::Start(&self.dir);
        for name in parents {
            let (next, stat) = open_child_dir(&current, OsStr::new(name))?;
            out.push(stat.identity);
            current = Walked::Opened(next);
        }
        out.push(lstat(&current, OsStr::new(last))?.identity);
        Ok(out)
    }

    /// The entries of a folder, sorted by name. A name that is not UTF-8 is left out: it cannot
    /// be written as a `RelPath`, so nothing could be done with it. `TooLarge` above
    /// [`MAX_LIST_ENTRIES`].
    pub fn list_dir(&self, rel: &RelPath) -> Result<Vec<(String, ObjectStat)>, FsError> {
        let dir = walk(&self.dir, rel.components())?;
        let mut out = Vec::new();
        for name in names_of(&dir, MAX_LIST_ENTRIES as u64)? {
            let stat = match lstat(&dir, &name) {
                Ok(stat) => stat,
                // Gone since the listing.
                Err(FsError::NotFound) => continue,
                Err(e) => return Err(e),
            };
            if let Ok(name) = name.into_string() {
                out.push((name, stat));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    /// Reads everything below a folder without following a link and without leaving its volume.
    pub fn snapshot_tree(
        &self,
        rel: &RelPath,
        limits: TreeLimits,
    ) -> Result<TreeSnapshot, FsError> {
        let dir = walk(&self.dir, rel.components())?;
        snapshot(&dir, limits).map(|(_, snap)| snap)
    }

    /// How large a file or a folder is, for display. A read only: it changes nothing, so it
    /// takes no permit, and what it returns cannot be used for a plan or a move.
    ///
    /// The path to `rel` is walked as for every operation: a link on the way or as the last
    /// name is `SymlinkInPath`, a missing name `NotFound`, anything that is neither file nor
    /// folder `NotADirectory`, a folder that cannot be opened or listed its own error. Those
    /// are the answers of [`snapshot_tree`](Self::snapshot_tree) for a folder. A single file
    /// gives its length and one entry.
    ///
    /// Below the folder nothing is an error. No link is followed: a link counts as one entry
    /// with no bytes. A folder that is closed or went away, something on another volume, a
    /// name that cannot be read, and the limits (`limits`, and [`HARD_MAX_DEPTH`]) each end
    /// their branch, and the answer says `complete: false` with what was counted until then.
    ///
    /// `limits.max_entries` is one budget for the whole walk: every name read from a listing
    /// counts against it when it is read. When it is used up, reading stops in every folder.
    /// So the walk reads and holds about that many names at most, however wide and deep the
    /// tree is. A folder below the depth limit is not read.
    pub fn measure_tree(&self, rel: &RelPath, limits: TreeLimits) -> Result<TreeMeasure, FsError> {
        self.measure_tree_reading(rel, limits)
            .map(|(measure, _)| measure)
    }

    /// [`measure_tree`](Self::measure_tree), and how many names the walk read from listings.
    /// The tests hold the walk to its budget with that number.
    fn measure_tree_reading(
        &self,
        rel: &RelPath,
        limits: TreeLimits,
    ) -> Result<(TreeMeasure, u64), FsError> {
        let Some((parent, name)) = walk_to_parent(&self.dir, rel)? else {
            return measure(&self.dir, limits);
        };
        let stat = lstat(&parent, name)?;
        match stat.kind {
            ObjectKind::File => Ok((
                TreeMeasure {
                    bytes: stat.size,
                    entries: 1,
                    complete: true,
                },
                0,
            )),
            ObjectKind::Symlink => Err(FsError::SymlinkInPath),
            ObjectKind::Other => Err(FsError::NotADirectory),
            ObjectKind::Directory => {
                let (dir, _) = open_child_dir(&parent, name)?;
                measure(&dir, limits)
            }
        }
    }

    /// What the object is now, in the form a plan records. A folder gets its tree summary.
    pub fn fingerprint(&self, rel: &RelPath, limits: TreeLimits) -> Result<Fingerprint, FsError> {
        let stat = self.stat(rel)?;
        let tree = if stat.kind == ObjectKind::Directory {
            let dir = walk(&self.dir, rel.components())?;
            let (top, snap) = snapshot(&dir, limits)?;
            if top.identity != stat.identity {
                return Err(FsError::IdentityChanged);
            }
            Some(snap.summary)
        } else {
            None
        };
        Ok(Fingerprint {
            identity: stat.identity,
            kind: stat.kind,
            size: stat.size,
            mtime_ns: stat.mtime_ns,
            tree,
        })
    }

    /// Reads a regular file of at most `max_bytes`. A link is refused, not followed.
    pub fn read_file(&self, rel: &RelPath, max_bytes: u64) -> Result<Vec<u8>, FsError> {
        let (parent, name) = walk_to_parent(&self.dir, rel)?.ok_or(invalid("read_file"))?;
        let before = lstat(&parent, name)?;
        match before.kind {
            ObjectKind::File => {}
            ObjectKind::Symlink => return Err(FsError::SymlinkInPath),
            ObjectKind::Directory | ObjectKind::Other => return Err(invalid("read_file")),
        }
        let mut options = existing_file_options();
        options.read(true);
        let file = parent
            .open_with(name, &options)
            .map_err(|e| map_io("read_file", &e))?;
        let opened = is_regular(&file)?;
        if opened.identity != before.identity {
            return Err(FsError::IdentityChanged);
        }
        if opened.size > max_bytes {
            return Err(FsError::TooLarge);
        }
        let mut bytes = Vec::new();
        // One byte more than allowed, to notice a file that grew since the check.
        file.take(max_bytes.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|e| map_io("read_file", &e))?;
        if bytes.len() as u64 > max_bytes {
            return Err(FsError::TooLarge);
        }
        Ok(bytes)
    }

    // ---- changing: the permit is checked against the mode first ----

    fn check(&self, permit: &MutationPermit) -> Result<(), FsError> {
        check_scope(self.mode, permit.scope())
    }

    /// Creates one new folder with mode `0700`. Its parent must exist. `AlreadyExists` if the
    /// name is taken.
    pub fn create_private_dir(
        &self,
        permit: &MutationPermit,
        rel: &RelPath,
    ) -> Result<FileIdentity, FsError> {
        self.check(permit)?;
        let (parent, name) = walk_to_parent(&self.dir, rel)?.ok_or(invalid("create_dir"))?;
        let mut builder = DirBuilder::new();
        builder.mode(0o700);
        parent
            .create_dir_with(name, &builder)
            .map_err(|e| map_io("create_dir", &e))?;
        let stat = lstat(&parent, name)?;
        if stat.kind != ObjectKind::Directory {
            return Err(FsError::IdentityChanged);
        }
        sync_dir(&parent)?;
        Ok(stat.identity)
    }

    /// Creates a new file with mode `0600`, writes it and syncs the file and its folder. Never
    /// writes into a file that exists and never through a link: `AlreadyExists` instead.
    pub fn write_new_file(
        &self,
        permit: &MutationPermit,
        rel: &RelPath,
        bytes: &[u8],
    ) -> Result<(), FsError> {
        self.check(permit)?;
        let (parent, name) = walk_to_parent(&self.dir, rel)?.ok_or(invalid("write_new_file"))?;
        let mut options = OpenOptions::new();
        options.write(true).create_new(true).mode(0o600);
        options.follow(FollowSymlinks::No);
        let mut file = parent
            .open_with(name, &options)
            .map_err(|e| map_io("write_new_file", &e))?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|e| map_io("write_new_file", &e))?;
        sync_dir(&parent)
    }

    /// Appends to a regular file and syncs it. The file is created with mode `0600` if it is
    /// not there. A link is refused, not followed.
    pub fn append_durable(
        &self,
        permit: &MutationPermit,
        rel: &RelPath,
        bytes: &[u8],
    ) -> Result<(), FsError> {
        self.check(permit)?;
        let (parent, name) = walk_to_parent(&self.dir, rel)?.ok_or(invalid("append"))?;
        let (mut file, created) = match lstat(&parent, name) {
            Ok(stat) => {
                match stat.kind {
                    ObjectKind::File => {}
                    ObjectKind::Symlink => return Err(FsError::SymlinkInPath),
                    ObjectKind::Directory | ObjectKind::Other => return Err(invalid("append")),
                }
                let mut options = existing_file_options();
                options.append(true);
                let file = parent
                    .open_with(name, &options)
                    .map_err(|e| map_io("append", &e))?;
                if is_regular(&file)?.identity != stat.identity {
                    return Err(FsError::IdentityChanged);
                }
                (file, false)
            }
            Err(FsError::NotFound) => {
                let mut options = OpenOptions::new();
                options.append(true).create_new(true).mode(0o600);
                options.follow(FollowSymlinks::No);
                let file = parent
                    .open_with(name, &options)
                    .map_err(|e| map_io("append", &e))?;
                (file, true)
            }
            Err(e) => return Err(e),
        };
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|e| map_io("append", &e))?;
        if created {
            sync_dir(&parent)?;
        }
        Ok(())
    }

    /// Opens a regular file of our own for locking, and creates it empty with mode `0600` if it
    /// is not there. By handle, like everything else: a link is refused, not followed. Nothing
    /// is written to the file. The caller locks the handle it gets.
    pub fn open_lock_file(
        &self,
        permit: &MutationPermit,
        rel: &RelPath,
    ) -> Result<std::fs::File, FsError> {
        self.check(permit)?;
        let (parent, name) = walk_to_parent(&self.dir, rel)?.ok_or(invalid("open_lock_file"))?;
        let file = match lstat(&parent, name) {
            Ok(stat) => {
                match stat.kind {
                    ObjectKind::File => {}
                    ObjectKind::Symlink => return Err(FsError::SymlinkInPath),
                    ObjectKind::Directory | ObjectKind::Other => {
                        return Err(invalid("open_lock_file"));
                    }
                }
                let mut options = existing_file_options();
                options.read(true).write(true);
                let file = parent
                    .open_with(name, &options)
                    .map_err(|e| map_io("open_lock_file", &e))?;
                if is_regular(&file)?.identity != stat.identity {
                    return Err(FsError::IdentityChanged);
                }
                file
            }
            Err(FsError::NotFound) => {
                let mut options = OpenOptions::new();
                options.read(true).write(true).create_new(true).mode(0o600);
                options.follow(FollowSymlinks::No);
                let file = parent
                    .open_with(name, &options)
                    .map_err(|e| map_io("open_lock_file", &e))?;
                sync_dir(&parent)?;
                file
            }
            Err(e) => return Err(e),
        };
        Ok(file.into_std())
    }

    /// Moves `from` to `to` with one rename that never replaces anything.
    ///
    /// The source must be the object `expect`. It is addressed by name in its parent and never
    /// opened, so a link is moved as a link. Source and destination must lie on one volume:
    /// `CrossVolume` otherwise, and nothing is copied. An existing destination gives
    /// `AlreadyExists`. After the rename the destination must be `expect`. If another object was
    /// put under the source name between the check and the rename, it is moved back and the
    /// result is `IdentityChanged`.
    pub fn rename_noreplace(
        &self,
        permit: &MutationPermit,
        from: &RelPath,
        to: &RelPath,
        expect: FileIdentity,
    ) -> Result<(), FsError> {
        self.check(permit)?;
        // A folder cannot be moved into itself, and a name is not moved onto itself.
        if to.starts_with(from) || from.starts_with(to) {
            return Err(invalid("rename"));
        }
        let (from_parent, from_name) = walk_to_parent(&self.dir, from)?.ok_or(invalid("rename"))?;
        let (to_parent, to_name) = walk_to_parent(&self.dir, to)?.ok_or(invalid("rename"))?;
        let source = lstat(&from_parent, from_name)?;
        if source.identity != expect {
            return Err(FsError::IdentityChanged);
        }
        let to_dev = dir_stat(&to_parent)?.identity.dev;
        if source.identity.dev != to_dev || dir_stat(&from_parent)?.identity.dev != to_dev {
            return Err(FsError::CrossVolume);
        }
        #[cfg(any(test, feature = "test-hooks"))]
        hooks::fire(hooks::Point::BeforeRename);
        rename_excl(&from_parent, from_name, &to_parent, to_name)?;
        match lstat(&to_parent, to_name) {
            Ok(moved) if moved.identity == expect => {}
            Ok(_) => {
                // Not what was checked. Put it back where it was taken from, again without
                // replacing anything. If that fails, the foreign object stays at `to` and the
                // error says `rename_back`: the caller must leave it there and tell a person.
                #[cfg(any(test, feature = "test-hooks"))]
                hooks::fire(hooks::Point::BeforeRenameBack);
                rename_excl(&to_parent, to_name, &from_parent, from_name).map_err(|e| {
                    let kind = match e {
                        FsError::Io { kind, .. } => kind,
                        FsError::AlreadyExists => ErrorKind::AlreadyExists,
                        FsError::NotFound => ErrorKind::NotFound,
                        _ => ErrorKind::Other,
                    };
                    FsError::Io {
                        op: "rename_back",
                        kind,
                    }
                })?;
                return Err(FsError::IdentityChanged);
            }
            // Already taken away again by someone else. There is nothing to put back.
            Err(FsError::NotFound) => return Err(FsError::IdentityChanged),
            Err(e) => return Err(e),
        }
        sync_dir(&from_parent)?;
        sync_dir(&to_parent)
    }

    /// Opens a folder of our own. It must hold a regular file named `marker`: `NotASandbox`
    /// otherwise. The caller checks what the marker says.
    pub fn open_private_dir(
        &self,
        permit: &MutationPermit,
        rel: &RelPath,
        marker: &str,
    ) -> Result<PrivateDir, FsError> {
        self.check(permit)?;
        if rel.is_root() || RelPath::new([marker]).is_err() {
            return Err(invalid("open_private_dir"));
        }
        let Walked::Opened(dir) = walk(&self.dir, rel.components())? else {
            return Err(invalid("open_private_dir"));
        };
        if read_marker_line(&dir, marker)?.is_none() {
            return Err(FsError::NotASandbox);
        }
        let identity = dir_stat(&dir)?.identity;
        Ok(PrivateDir {
            dir,
            identity,
            path: rel.clone(),
            mode: self.mode,
            marker: marker.to_owned(),
        })
    }
}

/// One rename that fails when the destination exists: `renameat2(RENAME_NOREPLACE)` on Linux,
/// `renameatx_np(RENAME_EXCL)` on macOS. There is no second method.
#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn rename_excl(from: &Dir, from_name: &OsStr, to: &Dir, to_name: &OsStr) -> Result<(), FsError> {
    use rustix::io::Errno;
    rustix::fs::renameat_with(from, from_name, to, to_name, RenameFlags::NOREPLACE).map_err(|e| {
        if e == Errno::EXIST || e == Errno::NOTEMPTY {
            FsError::AlreadyExists
        } else if e == Errno::XDEV {
            FsError::CrossVolume
        } else if e == Errno::INVAL || e == Errno::NOTSUP || e == Errno::NOSYS {
            // The file system does not know the flag.
            FsError::Unsupported
        } else {
            map_io("rename", &io::Error::from(e))
        }
    })
}

#[cfg(not(any(target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn rename_excl(_: &Dir, _: &OsStr, _: &Dir, _: &OsStr) -> Result<(), FsError> {
    let _ = RenameFlags::empty();
    Err(FsError::Unsupported)
}

impl PrivateDir {
    pub fn identity(&self) -> FileIdentity {
        self.identity
    }

    /// Where the folder is, below its root.
    pub fn path(&self) -> &RelPath {
        &self.path
    }

    /// Whether everything in `below` is free to be removed. On Windows a file a program runs
    /// from cannot be removed, and a purge asks first so that it removes all or nothing. macOS
    /// and Linux remove such a file without harm to the running program, so here the answer
    /// is always yes for something that is there. `NotFound` when `below` is not there.
    pub fn check_not_in_use(&self, below: &RelPath) -> Result<(), FsError> {
        let (parent, name) = walk_to_parent(&self.dir, below)?.ok_or(invalid("in_use_check"))?;
        lstat(&parent, name).map(|_| ())
    }

    /// Deletes `below` (a path inside this folder) with everything in it. For good.
    ///
    /// No link is followed: a link is removed as a link. A folder on another volume inside the
    /// tree stops it with `CrossVolume`. `below` must not be empty and must not be the marker
    /// file. If it fails half way, what was not yet removed stays.
    pub fn remove_tree(&self, permit: &MutationPermit, below: &RelPath) -> Result<(), FsError> {
        check_scope(self.mode, permit.scope())?;
        if below.components() == [self.marker.as_str()] {
            return Err(FsError::PermissionDenied);
        }
        let (parent, name) = walk_to_parent(&self.dir, below)?.ok_or(invalid("remove_tree"))?;
        remove_entry(&parent, name, self.identity.dev, 1)?;
        sync_dir(&parent)
    }

    /// Removes one regular file of our own, `below` this folder. A folder, a link or anything
    /// else under that name is left: `IdentityChanged`. Never the marker file.
    pub fn remove_file(&self, permit: &MutationPermit, below: &RelPath) -> Result<(), FsError> {
        check_scope(self.mode, permit.scope())?;
        if below.components() == [self.marker.as_str()] {
            return Err(FsError::PermissionDenied);
        }
        let (parent, name) = walk_to_parent(&self.dir, below)?.ok_or(invalid("remove_file"))?;
        if lstat(&parent, name)?.kind != ObjectKind::File {
            return Err(FsError::IdentityChanged);
        }
        parent
            .remove_file(name)
            .map_err(|e| map_io("remove_file", &e))?;
        sync_dir(&parent)
    }

    /// Removes one folder `below` this folder, and only when it is empty: `NotEmpty` otherwise,
    /// and nothing is touched. This is how a folder of our own is taken away outside a purge:
    /// whatever else got into it stays.
    pub fn remove_empty_dir(
        &self,
        permit: &MutationPermit,
        below: &RelPath,
    ) -> Result<(), FsError> {
        check_scope(self.mode, permit.scope())?;
        let (parent, name) = walk_to_parent(&self.dir, below)?.ok_or(invalid("remove_dir"))?;
        match lstat(&parent, name)?.kind {
            ObjectKind::Directory => {}
            ObjectKind::Symlink => return Err(FsError::SymlinkInPath),
            ObjectKind::File | ObjectKind::Other => return Err(FsError::NotADirectory),
        }
        // `rmdir` itself refuses a folder that holds anything, and a link.
        parent
            .remove_dir(name)
            .map_err(|e| map_io("remove_dir", &e))?;
        sync_dir(&parent)
    }
}

/// Places where a test can change the disk in the middle of an operation, to play another
/// program that acts between a check and the step after it. Compiled only into the tests of this
/// crate, and into the tests of a crate that asks for the `test-hooks` feature in its
/// dev-dependencies. The application never asks for it.
#[cfg(any(test, feature = "test-hooks"))]
pub mod hooks {
    use std::cell::RefCell;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Point {
        BetweenStatAndOpen,
        /// In `rename_noreplace`: the source was checked and is not yet moved.
        BeforeRename,
        /// In `rename_noreplace`: another object than the checked one was moved and is about to
        /// be put back.
        BeforeRenameBack,
    }

    type Hook = (Point, Box<dyn FnOnce()>);

    thread_local! {
        static HOOKS: RefCell<Vec<Hook>> = const { RefCell::new(Vec::new()) };
    }

    /// Runs `action` the next time this thread passes `point`. Once. Several hooks can wait.
    pub fn set(point: Point, action: impl FnOnce() + 'static) {
        HOOKS.with(|h| h.borrow_mut().push((point, Box::new(action))));
    }

    /// Whether a hook that was set is still waiting.
    pub fn pending() -> bool {
        HOOKS.with(|h| !h.borrow().is_empty())
    }

    pub(crate) fn fire(point: Point) {
        let action = HOOKS.with(|h| {
            let mut hooks = h.borrow_mut();
            let index = hooks.iter().position(|(at, _)| *at == point)?;
            Some(hooks.remove(index).1)
        });
        if let Some(action) = action {
            action();
        }
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod measure_tests;

#[cfg(test)]
mod owner_tests;

/// The tests of `open_real`. They exist only in a release test build and work in a temporary
/// folder. Run them on a test machine, never on a developer's own computer.
#[cfg(all(test, not(debug_assertions)))]
mod real_tests;
