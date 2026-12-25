//! What a folder is on the disk, for the question "do these two texts name the same folder".
//! Reads only.
//!
//! Compiled into a release build for Windows, where the binding (`real`) uses it, and into the
//! tests on Windows, where the made-up system looks at the folders of a test sandbox. An
//! ordinary debug build does not contain it.
//!
//! Unlike everything that changes something, this follows links. That is its job: a short
//! name (`LUMAVA~1`), a junction (`C:\Documents and Settings`) or a link is a second text for
//! the same folder, and the comparison must see through it. Nothing is ever opened for more
//! than its attributes, and nothing is done with the answer but comparing it.

use crate::command::{self, LookPath};
use crate::ports::PathLook;
use spidercleaner_core::FileIdentity;
use std::io::ErrorKind;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsHandle;
use std::path::{Component, Path, PathBuf, Prefix};

/// `FILE_READ_ATTRIBUTES`: the right to ask what an object is, and nothing else.
const READ_ATTRIBUTES: u32 = 0x80;
/// `FILE_FLAG_BACKUP_SEMANTICS`: what lets a folder be opened at all.
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
/// Others may read, write, rename and delete while the handle is open.
const SHARE_ALL: u32 = 1 | 2 | 4;

/// The identity of what `path` is: the serial number of its volume and its file index, the
/// same two numbers `spidercleaner-fsops` compares.
fn identity(path: &Path) -> Option<FileIdentity> {
    let file = std::fs::OpenOptions::new()
        .access_mode(READ_ATTRIBUTES)
        .share_mode(SHARE_ALL)
        .custom_flags(BACKUP_SEMANTICS)
        .open(path)
        .ok()?;
    let info = spidercleaner_winsys::fs::info(file.as_handle()).ok()?;
    Some(FileIdentity {
        dev: u64::from(info.volume_serial),
        ino: info.file_index,
    })
}

/// See [`PathLook`]. `path` must be a full path on a drive in the form
/// [`command::look_path`] writes: anything else is `Unknown`.
pub(crate) fn folder_chain(path: &str) -> PathLook {
    if command::look_path(Some(path)) != LookPath::Folder(path.to_owned()) {
        return PathLook::Unknown;
    }
    // The nearest part of the path that is there, as Windows itself names it after every
    // link, junction and short name is resolved.
    let mut current = PathBuf::from(path);
    let mut whole = true;
    let real = loop {
        match std::fs::canonicalize(&current) {
            Ok(real) => break real,
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
                match current.parent() {
                    Some(parent) if !parent.as_os_str().is_empty() && parent != current => {
                        current = parent.to_path_buf();
                        whole = false;
                    }
                    // Nothing of it is there, not even the drive.
                    _ => {
                        return PathLook::Found {
                            chain: Vec::new(),
                            whole: false,
                        };
                    }
                }
            }
            Err(_) => return PathLook::Unknown,
        }
    };
    // Only a local drive can be compared: a network path has other numbers.
    match real.components().next() {
        Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::VerbatimDisk(_)) => {}
        _ => return PathLook::Unknown,
    }
    let mut above: Vec<&Path> = real.ancestors().collect();
    above.reverse();
    let mut chain = Vec::with_capacity(above.len());
    for folder in above {
        // `\\?\C:` without the backslash is no folder.
        if folder.parent().is_none() && !folder.has_root() {
            continue;
        }
        match identity(folder) {
            Some(found) => chain.push(found),
            None => return PathLook::Unknown,
        }
    }
    if chain.is_empty() {
        return PathLook::Unknown;
    }
    PathLook::Found { chain, whole }
}
