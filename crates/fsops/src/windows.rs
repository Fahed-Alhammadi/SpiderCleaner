//! The file operations for Windows. A port of `unix.rs` over the same `cap-std` handles.
//!
//! The same rules hold: every name is reached from an opened folder, one name at a time, a
//! link or a junction on the way is an error, files are created exclusively, and nothing is
//! deleted outside a [`PrivateDir`]. There is no `unsafe` here: the things that need a call to
//! Windows itself are safe functions of `spidercleaner_winsys::fs`, and each of them works on
//! a handle and one name, never on a path.
//!
//! **Which calls go by handle, and which by the path of a handle.** Honestly, because the two
//! are not the same on Windows:
//!
//! - By handle and one name, through `spidercleaner_winsys::fs` (`NtCreateFile` with the
//!   folder's handle as its root): the open of every folder on the way, the open of the object
//!   that is moved, the rename, the open and the delete of every object of a purge, and the
//!   question whether a program runs from a file.
//! - Through `cap-std`, which on Windows asks the folder's handle for its full path, joins the
//!   name to it and opens that text: the status of a name, the listing of a folder, and the
//!   open, the creation and the removal of our own files. This is safe because every folder on
//!   the way is held open without the right for others to rename or delete it, so the path of
//!   the handle cannot come to mean another folder. It works only for a root on a local drive
//!   (`X:\...`): for a network path the joined text is no path at all. So a root that is not
//!   on a local drive is refused when it is opened ([`FsError::NotLocal`]).
//! - A name from a listing that Windows reads differently from how it is written (a dot or a
//!   space at the end, a device name) cannot be reached safely by such a path. A folder that
//!   holds one is not read: [`FsError::UnsupportedName`], never "not found".
//!
//! - **A folder on the way** is opened by its name inside the handle of the folder before it,
//!   as the object itself. The opened handle then says what it is. A reparse point of any kind
//!   (link, junction, mount point) is refused, and so is an object that is not the one the
//!   check before the open saw.
//! - **The move** opens the source by its name inside its parent's handle, as itself, asks the
//!   handle what it is, and renames that handle into the handle of the destination folder
//!   with "do not replace". So the object that moves is the object that was checked. Windows
//!   renames only inside one volume and never copies.
//! - **The purge** opens every object below a private folder the same way and removes it by
//!   its handle: a file, a link as a link, and a folder after it was emptied.
//!
//! **What Windows does not have, and says so with `FsError::Unsupported`:**
//! [`FsRoot::owner_uid`]. Windows has no user number of that kind.
//!
//! **What differs from macOS and Linux:**
//!
//! - A folder that is held open cannot be renamed or deleted by anybody, and neither can a
//!   folder above it. Windows itself refuses. So a folder cannot be swapped under an open
//!   handle here, where the other systems notice the swap afterwards.
//! - An object that another program holds open in a way that forbids a rename is not moved:
//!   `PermissionDenied`, and nothing has changed.
//! - **A running program holds no handle on its file.** Windows renames a folder whose `.exe`
//!   is running without a word, and a later purge would stop half way at that file. So before
//!   a move and before a purge every file of the tree is asked by a write open that writes
//!   nothing (`check_not_in_use`): `InUse` when a program runs from one, when another program
//!   holds one without sharing writing, or when a file that looks like a program cannot be
//!   asked (read-only, or not writable for the user). Nothing has changed then. A program
//!   that is started between this check and the rename is not seen: the check cannot be held
//!   open, because Windows does not rename a folder while a file in it is open.
//! - A purge does not change access lists. A folder its owner may not open stays, with
//!   `PermissionDenied`. A read-only file is removed.
//! - New files and folders get no mode bits. They inherit the access list of their parent.
//!   The data folder lies below the user's profile, which other users cannot read.
//! - A folder cannot be synced to the disk through these handles. Files are synced. The
//!   journal of NTFS keeps the folder entries consistent after a power cut.
//! - A name is refused when Windows would read it differently from how it is written: a
//!   colon (another stream of a file), a wildcard, a dot or a space at the end, a device name.
//! - The identity of an object is the serial number of its volume and its file index.

use crate::tree::{self, TreeRecord};
use crate::{
    FsError, HARD_MAX_DEPTH, MAX_LIST_ENTRIES, ObjectStat, RootMode, SANDBOX_MARKER,
    SANDBOX_MARKER_LINE, TreeLimits, TreeMeasure, TreeSnapshot, check_scope,
};
use cap_fs_ext::MetadataExt;
use cap_fs_ext::{FollowSymlinks, OpenOptionsFollowExt};
use cap_std::ambient_authority;
use cap_std::fs::{Dir, File, Metadata, OpenOptions};
use spidercleaner_core::{
    FileIdentity, Fingerprint, MutationPermit, ObjectKind, RelPath, TreeSummary,
};
use spidercleaner_winsys::fs as win;
use std::ffi::{OsStr, OsString};
use std::io::{self, ErrorKind, Read, Write};
use std::ops::Deref;
use std::os::windows::io::{AsHandle, BorrowedHandle};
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
    /// The marker file itself, as it was when the folder was opened. Names on Windows ignore
    /// letter case and have a second, short form (`SPIDER~1`), so the marker is known by what
    /// it is and not by how it is written.
    marker_identity: FileIdentity,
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

/// `ERROR_CANT_ACCESS_FILE` and `ERROR_STOPPED_ON_SYMLINK`: what an open that must not follow
/// says when the name is a link.
const LINK_ERRORS: [i32; 2] = [1920, 681];
/// `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`: another program holds the file.
const BUSY_ERRORS: [i32; 2] = [32, 33];
/// `ERROR_DIRECTORY`: the name is not a folder. `ERROR_NOT_SAME_DEVICE`, `ERROR_DIR_NOT_EMPTY`.
const ERROR_DIRECTORY: i32 = 267;
const ERROR_NOT_SAME_DEVICE: i32 = 17;
const ERROR_DIR_NOT_EMPTY: i32 = 145;

fn map_io(op: &'static str, e: &io::Error) -> FsError {
    match e.raw_os_error() {
        Some(code) if LINK_ERRORS.contains(&code) => return FsError::SymlinkInPath,
        Some(code) if BUSY_ERRORS.contains(&code) => return FsError::PermissionDenied,
        Some(ERROR_DIRECTORY) => return FsError::NotADirectory,
        Some(ERROR_NOT_SAME_DEVICE) => return FsError::CrossVolume,
        Some(ERROR_DIR_NOT_EMPTY) => return FsError::NotEmpty,
        _ => {}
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

/// An error number of Windows, from `spidercleaner_winsys::fs`.
fn map_code(op: &'static str, code: u32) -> FsError {
    map_io(
        op,
        &io::Error::from_raw_os_error(i32::try_from(code).unwrap_or(i32::MAX)),
    )
}

/// The identity of an opened object: the serial number of its volume and its file index, the
/// same two numbers the status of a name gives.
fn identity_of(info: &win::HandleInfo) -> FileIdentity {
    FileIdentity {
        dev: u64::from(info.volume_serial),
        ino: info.file_index,
    }
}

fn invalid(op: &'static str) -> FsError {
    FsError::Io {
        op,
        kind: ErrorKind::InvalidInput,
    }
}

/// Names Windows would read differently from how they are written. `RelPath` already refuses
/// separators and control characters.
fn check_name(name: &str) -> Result<(), FsError> {
    const DEVICES: [&str; 24] = [
        "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7", "com8",
        "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8", "lpt9", "conin$",
        "conout$",
    ];
    let stem = name.split('.').next().unwrap_or(name).trim_end_matches(' ');
    let odd = name
        .chars()
        .any(|c| matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|'));
    if odd
        || name.ends_with('.')
        || name.ends_with(' ')
        || DEVICES.contains(&stem.to_ascii_lowercase().as_str())
    {
        return Err(invalid("name"));
    }
    Ok(())
}

/// The same check for a name that came from a listing. Such a name is there, so the answer is
/// not "invalid input" and never "not found": the folder holds something this code cannot
/// reach safely. A name that is not Unicode is the same case.
fn check_listed_name(name: &OsStr) -> Result<(), FsError> {
    match name.to_str() {
        Some(text) if check_name(text).is_ok() => Ok(()),
        _ => Err(FsError::UnsupportedName),
    }
}

/// `ERROR_FILE_NOT_FOUND`, `ERROR_PATH_NOT_FOUND`, `ERROR_ACCESS_DENIED`.
const ERROR_FILE_NOT_FOUND: u32 = 2;
const ERROR_PATH_NOT_FOUND: u32 = 3;
const ERROR_ACCESS_DENIED: u32 = 5;

/// Whether the file `name` in `dir` is free: no program runs from it and no other program
/// holds it without sharing writing. Reads only.
///
/// A file that cannot be opened for writing at all (read-only, or the user may not write it)
/// cannot be asked that way. Such a file counts as free only when it cannot be a program:
/// every program file of Windows starts with the two letters `MZ`. One that does, or that
/// cannot even be read, is `InUse`: nobody knows.
fn check_file_not_in_use(dir: BorrowedHandle<'_>, name: &OsStr) -> Result<(), FsError> {
    match win::open_file_for_write_check_at(dir, name) {
        Ok(_) => Ok(()),
        Err(code) if BUSY_ERRORS.contains(&i32::try_from(code).unwrap_or(i32::MAX)) => {
            Err(FsError::InUse)
        }
        Err(ERROR_ACCESS_DENIED) => {
            let Ok(handle) = win::open_file_for_read_at(dir, name) else {
                return Err(FsError::InUse);
            };
            let mut first = [0u8; 2];
            let mut file = std::fs::File::from(handle);
            match file.read(&mut first) {
                Ok(2) if first == *b"MZ" => Err(FsError::InUse),
                Ok(_) => Ok(()),
                Err(_) => Err(FsError::InUse),
            }
        }
        // Gone since the listing: nothing to ask. The move itself checks what it moves.
        Err(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => Ok(()),
        Err(code) => Err(map_code("in_use_check", code)),
    }
}

/// Asks every file of `name` in `parent`, and of everything below it, whether it is free
/// (`check_file_not_in_use`). Follows no link and changes nothing. `InUse` at the first file
/// that is not free.
fn check_not_in_use(parent: BorrowedHandle<'_>, name: &OsStr, depth: u32) -> Result<(), FsError> {
    // A file that opens for writing is free, and that is the usual case: one open per file.
    match win::open_file_for_write_check_at(parent, name) {
        Ok(_) => return Ok(()),
        Err(code) if BUSY_ERRORS.contains(&i32::try_from(code).unwrap_or(i32::MAX)) => {
            return Err(FsError::InUse);
        }
        Err(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => return Ok(()),
        // A folder, a read-only file, or something the user may not write: look what it is.
        Err(_) => {}
    }
    let look = match win::open_for_look_at(parent, name) {
        Ok(look) => look,
        Err(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => return Ok(()),
        Err(code) => return Err(map_code("in_use_check", code)),
    };
    let info = win::info(look.as_handle()).map_err(|code| map_code("stat", code))?;
    // A link or a junction is moved and removed as itself. What it points to is not touched,
    // so it is not asked. (A folder that a volume is mounted in is refused elsewhere.)
    if info.is_reparse_point() {
        return Ok(());
    }
    if !info.is_directory() {
        return check_file_not_in_use(parent, name);
    }
    if depth > HARD_MAX_DEPTH {
        return Err(FsError::TooLarge);
    }
    drop(look);
    let listing =
        win::open_dir_at(parent, name, true).map_err(|code| map_code("open_dir", code))?;
    let listed = win::info(listing.as_handle()).map_err(|code| map_code("stat", code))?;
    if identity_of(&listed) != identity_of(&info) || listed.is_reparse_point() {
        return Err(FsError::IdentityChanged);
    }
    let dir = Dir::from_std_file(std::fs::File::from(listing));
    for child in names_of(&dir, u64::MAX)? {
        check_listed_name(&child)?;
        check_not_in_use(dir.as_handle(), &child, depth + 1)?;
    }
    Ok(())
}

fn check_names(parts: &[String]) -> Result<(), FsError> {
    parts.iter().try_for_each(|name| check_name(name))
}

/// Nanoseconds since 1970 of the last change. Zero when the system gives none.
fn mtime_ns(meta: &Metadata) -> i64 {
    let Ok(modified) = meta.modified() else {
        return 0;
    };
    let modified = modified.into_std();
    match modified.duration_since(std::time::UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_nanos()).map_or(i64::MIN, |n| -n),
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
        mtime_ns: if is_file { mtime_ns(meta) } else { 0 },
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

/// Whether the link `name` in `parent` is a folder that another volume is mounted in.
///
/// Windows shows such a folder as a junction, and its handle reports the volume of the folder
/// it lies in, so the comparison of the volume numbers cannot see it. The name the junction
/// stores can: a mounted folder names a volume. It is read from the junction itself and
/// nothing behind it is opened. An answer that cannot be read counts as yes, so that such a
/// folder is never moved or removed as if it were a plain link.
fn is_mounted_volume(parent: BorrowedHandle<'_>, name: &OsStr) -> Result<bool, FsError> {
    let look = win::open_for_look_at(parent, name).map_err(|code| map_code("stat", code))?;
    Ok(win::is_volume_mount_point(look.as_handle()).unwrap_or(true))
}

/// Opens the folder `name` in `parent`: check, open by handle as the object itself, and ask
/// the opened handle what it is.
///
/// The open goes through the handle of `parent` and takes one name. It never follows: a link
/// or a junction is opened as itself, and then refused here. While the returned handle is
/// open, nobody can rename or delete the folder or one of the folders above it.
fn open_child_dir(parent: &Dir, name: &OsStr) -> Result<(Dir, ObjectStat), FsError> {
    let before = lstat(parent, name)?;
    match before.kind {
        ObjectKind::Directory => {}
        ObjectKind::Symlink => return Err(FsError::SymlinkInPath),
        ObjectKind::File | ObjectKind::Other => return Err(FsError::NotADirectory),
    }
    #[cfg(any(test, feature = "test-hooks"))]
    hooks::fire(hooks::Point::BetweenStatAndOpen);
    let handle = match win::open_dir_at(parent.as_handle(), name, false) {
        Ok(handle) => handle,
        // A file link put there since the check is "not a folder" to Windows.
        Err(code) => {
            if matches!(lstat(parent, name), Ok(now) if now.kind == ObjectKind::Symlink) {
                return Err(FsError::SymlinkInPath);
            }
            return Err(map_code("open_dir", code));
        }
    };
    let info = win::info(handle.as_handle()).map_err(|code| map_code("stat", code))?;
    // Any reparse point: a link, a junction, a mount point, and every kind this code does
    // not know. None is passed through.
    if info.is_reparse_point() {
        return Err(FsError::SymlinkInPath);
    }
    if !info.is_directory() {
        return Err(FsError::NotADirectory);
    }
    let identity = identity_of(&info);
    if identity != before.identity {
        return Err(FsError::IdentityChanged);
    }
    let opened = ObjectStat {
        identity,
        kind: ObjectKind::Directory,
        size: 0,
        mtime_ns: 0,
        nlink: u64::from(info.links),
    };
    Ok((Dir::from_std_file(std::fs::File::from(handle)), opened))
}

/// Opens the folder `parts` below `start`, one name at a time.
fn walk<'a>(start: &'a Dir, parts: &[String]) -> Result<Walked<'a>, FsError> {
    check_names(parts)?;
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
    check_name(name)?;
    Ok(Some((walk(start, parents)?, OsStr::new(name))))
}

/// On Windows a folder cannot be flushed through these handles. The files themselves are
/// synced, and NTFS keeps its folder entries in its own journal: after a power cut a rename
/// is there as a whole or not at all, and the recovery journal is written for both. Kept as a
/// function so the code reads like the Unix side and the place for a real flush is marked.
#[allow(clippy::unnecessary_wraps)]
fn sync_dir(_dir: &Dir) -> Result<(), FsError> {
    Ok(())
}

/// Options for opening a file that is already there: never through a link.
fn existing_file_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.follow(FollowSymlinks::No);
    options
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

/// A root must lie on a local drive: what Windows itself calls the folder, after every link
/// and every drive letter is resolved, must be `X:\...`. A network path (`\\server\share`,
/// or a drive letter that stands for one) is `NotLocal`: the listing and the status of a name
/// go through the path of a handle here, and for a network path that text is no path.
///
/// The question is asked by path, before the open, and only to refuse. Nothing is opened from
/// its answer.
fn check_local(dir: &Path) -> Result<(), FsError> {
    use std::path::{Component, Prefix};
    let real = std::fs::canonicalize(dir).map_err(|e| map_io("open_root", &e))?;
    match real.components().next() {
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::VerbatimDisk(_) | Prefix::Disk(_)) =>
        {
            Ok(())
        }
        _ => Err(FsError::NotLocal),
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
        // The status of a name goes through a path, and so does the listing of a folder
        // opened from here. A name Windows reads differently would be another object there.
        check_listed_name(&name)?;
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
        // A folder that a volume is mounted in looks like a junction on this volume.
        if stat.kind == ObjectKind::Symlink
            && is_mounted_volume(dir.as_handle(), &name).map_err(|e| match e {
                FsError::NotFound => FsError::IdentityChanged,
                other => other,
            })?
        {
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
        prefix.extend_from_slice(name.as_encoded_bytes());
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
        // The status of a name goes through a path. A name Windows reads differently would
        // be another object there: it is left out.
        if check_listed_name(&name).is_err() {
            walk.out.complete = false;
            continue;
        }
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
        // A folder that a volume is mounted in looks like a junction on this volume. One that
        // cannot be asked counts as such.
        if stat.kind == ObjectKind::Symlink
            && is_mounted_volume(dir.as_handle(), &name).unwrap_or(true)
        {
            walk.out.complete = false;
            continue;
        }
        walk.out.entries += 1;
        match stat.kind {
            ObjectKind::File => walk.out.bytes = walk.out.bytes.saturating_add(stat.size),
            // A link or a junction is one entry and is never followed.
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

/// Removes `name` in the opened folder `parent` with everything below it. Follows nothing and
/// stays on the volume `dev`.
///
/// Every object is opened by its name inside the handle of its folder, as itself, with the
/// right to delete, and is held until it is gone. So what is removed is what was looked at,
/// and nobody can put something else under the name in between. A link or a junction is
/// removed as itself: what it points to is not touched. A folder that a volume is mounted in
/// stops the removal with `CrossVolume` and stays.
fn remove_entry(
    permit: &MutationPermit,
    parent: BorrowedHandle<'_>,
    name: &OsStr,
    dev: u64,
    depth: u32,
) -> Result<(), FsError> {
    let object =
        win::open_for_change_at(parent, name).map_err(|code| map_code("remove_open", code))?;
    let info = win::info(object.as_handle()).map_err(|code| map_code("stat", code))?;
    // A link is removed as itself. A folder that a volume is mounted in is not: it stays, as
    // on the other systems, and so does everything on that volume.
    if info.is_reparse_point() && win::is_volume_mount_point(object.as_handle()).unwrap_or(true) {
        return Err(FsError::CrossVolume);
    }
    if info.is_directory() && !info.is_reparse_point() {
        if u64::from(info.volume_serial) != dev {
            return Err(FsError::CrossVolume);
        }
        if depth > HARD_MAX_DEPTH {
            return Err(FsError::TooLarge);
        }
        // A second handle for the listing. It must allow the delete that `object` holds.
        let listing =
            win::open_dir_at(parent, name, true).map_err(|code| map_code("open_dir", code))?;
        let listed = win::info(listing.as_handle()).map_err(|code| map_code("stat", code))?;
        if identity_of(&listed) != identity_of(&info) || listed.is_reparse_point() {
            return Err(FsError::IdentityChanged);
        }
        let dir = Dir::from_std_file(std::fs::File::from(listing));
        // The listing goes through the path of the handle. For a folder whose name Windows
        // reads differently it would answer "not found" for a folder that is there, and a
        // caller would take that as "already gone". `remove_tree` has refused such a tree
        // before anything was removed; this is the same answer for one that appeared since.
        let children = names_of(&dir, u64::MAX).map_err(|e| match e {
            FsError::NotFound => FsError::UnsupportedName,
            other => other,
        })?;
        for child in children {
            check_listed_name(&child)?;
            remove_entry(permit, dir.as_handle(), &child, dev, depth + 1)?;
        }
    }
    win::delete(permit, object.as_handle()).map_err(|code| map_code("remove", code))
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
        check_local(empty_dir)?;
        let dir = Dir::open_ambient_dir(empty_dir, ambient_authority())
            .map_err(|e| map_io("open_root", &e))?;
        if !names_of(&dir, 1).is_ok_and(|names| names.is_empty()) {
            return Err(FsError::AlreadyExists);
        }
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        options.follow(FollowSymlinks::No);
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
        check_local(dir)?;
        let handle =
            Dir::open_ambient_dir(dir, ambient_authority()).map_err(|e| map_io("open_root", &e))?;
        Self::from_dir(handle, dir)
    }

    /// Opens a real folder of the system as a root: the user's profile folder. **Release
    /// builds only**, and only with a `RealRoots` permit, which a release build gets only under
    /// the released identifier. A debug build cannot name this function.
    ///
    /// `dir` must be an absolute path on a local drive (`NotLocal` for a network path or a
    /// drive letter that stands for one) whose last name is a folder and not a link or a
    /// junction. Names before the last one are resolved by the system, as they are for every
    /// program. The last name is opened from its parent by handle, without following, and
    /// checked by identity. Everything below the opened folder is then reached by handle, as
    /// in a sandbox.
    #[cfg(not(debug_assertions))]
    pub fn open_real(dir: &Path, permit: &MutationPermit) -> Result<FsRoot, FsError> {
        check_scope(RootMode::Real, permit.scope())?;
        if !dir.is_absolute() {
            return Err(invalid("open_root"));
        }
        check_local(dir)?;
        let handle = match (dir.parent(), dir.file_name()) {
            (Some(parent), Some(name)) => {
                let parent = Dir::open_ambient_dir(parent, ambient_authority())
                    .map_err(|e| map_io("open_root", &e))?;
                open_child_dir(&parent, name)?.0
            }
            // The top of a drive. It has no name that could be a link.
            _ => Dir::open_ambient_dir(dir, ambient_authority())
                .map_err(|e| map_io("open_root", &e))?,
        };
        let identity = dir_stat(&handle)?.identity;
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

    /// Windows has no user number of this kind: always `Unsupported`. Only the adapter for
    /// macOS asks.
    pub fn owner_uid(&self, _rel: &RelPath) -> Result<u32, FsError> {
        Err(FsError::Unsupported)
    }

    /// The identities of the root and of every name on the way, the last one included. One more
    /// than the path has names. Used to see whether a path passes through a folder that must be
    /// left out, whatever that folder is called.
    pub fn identities_on_path(&self, rel: &RelPath) -> Result<Vec<FileIdentity>, FsError> {
        let mut out = vec![self.identity];
        let Some((last, parents)) = rel.components().split_last() else {
            return Ok(out);
        };
        check_names(rel.components())?;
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
    /// The path to `rel` is walked as for every operation: a link or a junction on the way or
    /// as the last name is `SymlinkInPath`, a missing name `NotFound`, anything that is neither
    /// file nor folder `NotADirectory`, a folder that cannot be opened or listed its own error.
    /// Those are the answers of [`snapshot_tree`](Self::snapshot_tree) for a folder. A single
    /// file gives its length and one entry.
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

    /// Creates one new folder. It inherits the access list of its parent. The parent must
    /// exist. `AlreadyExists` if the name is taken.
    pub fn create_private_dir(
        &self,
        permit: &MutationPermit,
        rel: &RelPath,
    ) -> Result<FileIdentity, FsError> {
        self.check(permit)?;
        let (parent, name) = walk_to_parent(&self.dir, rel)?.ok_or(invalid("create_dir"))?;
        parent
            .create_dir(name)
            .map_err(|e| map_io("create_dir", &e))?;
        let stat = lstat(&parent, name)?;
        if stat.kind != ObjectKind::Directory {
            return Err(FsError::IdentityChanged);
        }
        sync_dir(&parent)?;
        Ok(stat.identity)
    }

    /// Creates a new file, writes it and syncs it. Never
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
        options.write(true).create_new(true);
        options.follow(FollowSymlinks::No);
        let mut file = parent.open_with(name, &options).map_err(|e| {
            // Windows says "access denied" when the name is taken by a folder or a link.
            match map_io("write_new_file", &e) {
                FsError::PermissionDenied if lstat(&parent, name).is_ok() => FsError::AlreadyExists,
                other => other,
            }
        })?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|e| map_io("write_new_file", &e))?;
        sync_dir(&parent)
    }

    /// Appends to a regular file and syncs it. The file is created if it is not there. A link is refused, not followed.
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
                options.append(true).create_new(true);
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

    /// Opens a regular file of our own for locking, and creates it empty if it is not there. By handle, like everything else: a link is refused, not followed. Nothing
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
                options.read(true).write(true).create_new(true);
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
    /// The source must be the object `expect`. It is opened by its name inside the handle of
    /// its parent, as itself (a link is moved as a link), and the opened handle must be
    /// `expect`: `IdentityChanged` otherwise, and nothing has moved. That handle is then
    /// renamed into the handle of the destination folder. So what moves is what was checked,
    /// whatever happens to the name in between.
    ///
    /// Source and destination must lie on one volume: `CrossVolume` otherwise, and nothing is
    /// copied. An existing destination gives `AlreadyExists`, also when it differs only in
    /// letter case. An object that another program holds open so that it cannot be renamed
    /// gives `PermissionDenied`. A file, or a folder with a file, that a program is running
    /// from or that another program holds without sharing writing gives `InUse`, and so does
    /// a program file that cannot be asked (see `check_file_not_in_use`). A folder that holds
    /// a name Windows reads differently gives `UnsupportedName`.
    /// In every error case the source is where it was.
    pub fn rename_noreplace(
        &self,
        permit: &MutationPermit,
        from: &RelPath,
        to: &RelPath,
        expect: FileIdentity,
    ) -> Result<(), FsError> {
        self.check(permit)?;
        // A folder cannot be moved into itself, and a name is not moved onto itself. Names on
        // Windows ignore letter case, so the text is compared without it.
        if starts_with_ignoring_case(to, from) || starts_with_ignoring_case(from, to) {
            return Err(invalid("rename"));
        }
        let (from_parent, from_name) = walk_to_parent(&self.dir, from)?.ok_or(invalid("rename"))?;
        let (to_parent, to_name) = walk_to_parent(&self.dir, to)?.ok_or(invalid("rename"))?;
        // The same question by identity: a folder has a second, short name (`PROGRA~1`), and
        // the text above cannot know it. The destination must not lie in the source.
        let to_parent_path = to.parent().ok_or(invalid("rename"))?;
        if self.identities_on_path(&to_parent_path)?.contains(&expect) {
            return Err(invalid("rename"));
        }
        let source = lstat(&from_parent, from_name)?;
        if source.identity != expect {
            return Err(FsError::IdentityChanged);
        }
        let to_dev = dir_stat(&to_parent)?.identity.dev;
        if source.identity.dev != to_dev || dir_stat(&from_parent)?.identity.dev != to_dev {
            return Err(FsError::CrossVolume);
        }
        // The mounted folder of another volume itself. A folder that holds one is found by
        // the fingerprint its caller takes, and by the walk below.
        if source.kind == ObjectKind::Symlink
            && is_mounted_volume(from_parent.as_handle(), from_name)?
        {
            return Err(FsError::CrossVolume);
        }
        // A program that runs from a file of the folder holds no handle, and Windows would
        // move the folder under it. Asked before anything changes.
        check_not_in_use(from_parent.as_handle(), from_name, 1)?;
        #[cfg(any(test, feature = "test-hooks"))]
        hooks::fire(hooks::Point::BeforeRename);
        {
            let object = win::open_for_change_at(from_parent.as_handle(), from_name)
                .map_err(|code| map_code("rename_open", code))?;
            let info = win::info(object.as_handle()).map_err(|code| map_code("stat", code))?;
            // Another object under the name since the check. Nothing was moved, so there is
            // nothing to put back.
            if identity_of(&info) != expect {
                return Err(FsError::IdentityChanged);
            }
            win::rename_no_replace(permit, object.as_handle(), to_parent.as_handle(), to_name)
                .map_err(|code| map_code("rename", code))?;
        }
        match lstat(&to_parent, to_name) {
            Ok(moved) if moved.identity == expect => {}
            // Taken away again by someone else, or something else is under the name now. The
            // object that was moved is the checked one, so nothing foreign needs to go back.
            Ok(_) | Err(FsError::NotFound) => return Err(FsError::IdentityChanged),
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
        if rel.is_root() || RelPath::new([marker]).is_err() || check_name(marker).is_err() {
            return Err(invalid("open_private_dir"));
        }
        let Walked::Opened(dir) = walk(&self.dir, rel.components())? else {
            return Err(invalid("open_private_dir"));
        };
        if read_marker_line(&dir, marker)?.is_none() {
            return Err(FsError::NotASandbox);
        }
        let identity = dir_stat(&dir)?.identity;
        let marker_identity = lstat(&dir, OsStr::new(marker))?.identity;
        Ok(PrivateDir {
            dir,
            identity,
            path: rel.clone(),
            mode: self.mode,
            marker: marker.to_owned(),
            marker_identity,
        })
    }
}

/// Whether `path` is `prefix` or lies in it, compared name by name without letter case.
fn starts_with_ignoring_case(path: &RelPath, prefix: &RelPath) -> bool {
    let (path, prefix) = (path.components(), prefix.components());
    path.len() >= prefix.len()
        && path
            .iter()
            .zip(prefix)
            .all(|(a, b)| a.to_lowercase() == b.to_lowercase())
}

impl PrivateDir {
    pub fn identity(&self) -> FileIdentity {
        self.identity
    }

    /// Where the folder is, below its root.
    pub fn path(&self) -> &RelPath {
        &self.path
    }

    /// Deletes `below` (a path inside this folder) with everything in it. For good.
    ///
    /// No link is followed: a link or a junction is removed as itself. `below` must not be
    /// empty and must not be the marker file, under any spelling.
    ///
    /// Before anything is removed, every file of the tree is asked whether a program runs
    /// from it or holds it ([`PrivateDir::check_not_in_use`]): `InUse` then, and nothing was
    /// removed. If it still fails half way, what was not yet removed stays.
    pub fn remove_tree(&self, permit: &MutationPermit, below: &RelPath) -> Result<(), FsError> {
        check_scope(self.mode, permit.scope())?;
        if below.components() == [self.marker.as_str()] {
            return Err(FsError::PermissionDenied);
        }
        let (parent, name) = walk_to_parent(&self.dir, below)?.ok_or(invalid("remove_tree"))?;
        // The marker under another spelling: another letter case, its short name, a second
        // name for the same file.
        if lstat(&parent, name)?.identity == self.marker_identity {
            return Err(FsError::PermissionDenied);
        }
        check_not_in_use(parent.as_handle(), name, 1)?;
        remove_entry(permit, parent.as_handle(), name, self.identity.dev, 1)?;
        sync_dir(&parent)
    }

    /// Whether everything in `below` (a path inside this folder) is free to be removed: no
    /// program runs from a file of it and no other program holds one. Reads only, so it takes
    /// no permit. `InUse` otherwise, `UnsupportedName` for a name that cannot be reached
    /// safely, `NotFound` when `below` is not there.
    ///
    /// A purge asks this before it writes down that it will remove, so that an item is
    /// removed as a whole or not at all.
    pub fn check_not_in_use(&self, below: &RelPath) -> Result<(), FsError> {
        let (parent, name) = walk_to_parent(&self.dir, below)?.ok_or(invalid("in_use_check"))?;
        lstat(&parent, name)?;
        check_not_in_use(parent.as_handle(), name, 1)
    }

    /// Removes one regular file of our own, `below` this folder. A folder, a link or anything
    /// else under that name is left: `IdentityChanged`. Never the marker file.
    pub fn remove_file(&self, permit: &MutationPermit, below: &RelPath) -> Result<(), FsError> {
        check_scope(self.mode, permit.scope())?;
        if below.components() == [self.marker.as_str()] {
            return Err(FsError::PermissionDenied);
        }
        let (parent, name) = walk_to_parent(&self.dir, below)?.ok_or(invalid("remove_file"))?;
        let found = lstat(&parent, name)?;
        // The marker under any other spelling: another letter case, its short name, a second
        // name (hard link) for the same file.
        if found.identity == self.marker_identity {
            return Err(FsError::PermissionDenied);
        }
        if found.kind != ObjectKind::File {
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
        // The system itself refuses to remove a folder that holds anything.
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
        /// In `rename_noreplace`: the source was checked by name and is not yet opened.
        BeforeRename,
        /// On macOS and Linux: another object than the checked one was moved and is about to
        /// be put back. Never reached on Windows, where the object is checked through the
        /// handle that is renamed. Kept so that tests of other crates compile.
        #[allow(dead_code)]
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

/// The tests of `measure_tree`.
#[cfg(test)]
mod measure_tests;

/// The tests of the move and of the purge.
#[cfg(test)]
mod move_tests;

/// The tests of `open_real`. They exist only in a release test build and work in a temporary
/// folder. Run them on a test machine, never on a developer's own computer.
#[cfg(all(test, not(debug_assertions)))]
mod real_tests;
