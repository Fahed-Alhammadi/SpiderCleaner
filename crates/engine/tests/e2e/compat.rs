//! What the tests need from the system and what differs between Unix and Windows: making a
//! link, the rights of a file, and the metadata a restore must bring back.

use std::fs::Metadata;
use std::io;
use std::path::Path;

#[cfg(unix)]
pub use std::os::unix::fs::symlink;

/// A link on Windows. To a folder it is a junction, which every account may make. To a file,
/// or to nothing, it is a symbolic link to a file, which needs a right that an account without
/// administrator rights has only with Developer Mode switched on.
#[cfg(windows)]
pub fn symlink<P: AsRef<Path>, Q: AsRef<Path>>(target: P, link: Q) -> io::Result<()> {
    let (target, link) = (target.as_ref(), link.as_ref());
    let backslashes =
        |path: &Path| std::path::PathBuf::from(path.to_string_lossy().replace('/', "\\"));
    let resolved = if target.is_absolute() {
        target.to_path_buf()
    } else {
        link.parent().unwrap().join(target)
    };
    if resolved.is_dir() {
        let system = std::env::var_os("SystemRoot").expect("SystemRoot is set on Windows");
        let cmd = Path::new(&system).join("System32").join("cmd.exe");
        let done = std::process::Command::new(cmd)
            .args(["/d", "/c", "mklink", "/J"])
            .arg(backslashes(link))
            .arg(backslashes(&resolved))
            .output()?;
        if done.status.success() {
            Ok(())
        } else {
            Err(io::Error::other(
                String::from_utf8_lossy(&done.stderr).into_owned(),
            ))
        }
    } else {
        std::os::windows::fs::symlink_file(backslashes(target), link).map_err(|e| {
            if e.raw_os_error() == Some(1314) {
                io::Error::other(
                    "this account may not make symbolic links: run the tests with \
                     administrator rights or switch on Developer Mode",
                )
            } else {
                e
            }
        })
    }
}

/// Removes a link itself. On Windows a link to a folder is removed like a folder.
pub fn remove_link(link: &Path) -> io::Result<()> {
    if cfg!(windows) && std::fs::metadata(link).is_ok_and(|m| m.is_dir()) {
        std::fs::remove_dir(link)
    } else {
        std::fs::remove_file(link)
    }
}

/// Sets the rights of a file or folder. On Windows only "read-only" exists: it is set when
/// the mode lets nobody write.
pub fn set_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }
    #[cfg(windows)]
    {
        let mut permissions = std::fs::metadata(path).unwrap().permissions();
        permissions.set_readonly(mode & 0o222 == 0);
        std::fs::set_permissions(path, permissions).unwrap();
    }
}

/// The metadata a move and a restore must keep.
#[derive(Debug, PartialEq, Eq)]
pub struct Kept {
    pub mode: u32,
    pub mtime: (i64, i64),
    pub ino: u64,
    pub nlink: u64,
    pub uid: u32,
    pub gid: u32,
}

#[cfg(unix)]
pub fn kept(meta: &Metadata) -> Kept {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    Kept {
        mode: meta.permissions().mode(),
        mtime: (meta.mtime(), meta.mtime_nsec()),
        ino: meta.ino(),
        nlink: meta.nlink(),
        uid: meta.uid(),
        gid: meta.gid(),
    }
}

/// On Windows: the attribute bits (read-only, hidden and the others), the time of the last
/// change and the time of creation. The standard library gives no file index there. That the
/// object is the same one is checked by the engine's own fingerprints.
#[cfg(windows)]
pub fn kept(meta: &Metadata) -> Kept {
    use std::os::windows::fs::MetadataExt;
    Kept {
        mode: meta.file_attributes(),
        mtime: (
            i64::try_from(meta.last_write_time()).unwrap(),
            i64::try_from(meta.creation_time()).unwrap(),
        ),
        ino: 0,
        nlink: 0,
        uid: 0,
        gid: 0,
    }
}
