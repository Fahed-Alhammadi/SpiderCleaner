//! What the tests need from the system and what differs between Unix and Windows: making a
//! link, making a special file, and the identity of an object.

use spidercleaner_core::FileIdentity;
use std::io;
use std::path::Path;

#[cfg(unix)]
pub(super) use std::os::unix::fs::symlink;

/// Puts a socket at `path`. It is made under a short name first, because the path of a socket
/// may not be long.
#[cfg(unix)]
pub(super) fn socket_at(tmp: &Path, path: &Path) {
    let short = tmp.join("s");
    drop(std::os::unix::net::UnixListener::bind(&short).unwrap());
    std::fs::rename(&short, path).unwrap();
}

#[cfg(unix)]
pub(super) fn identity_of(path: &Path) -> FileIdentity {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::symlink_metadata(path).unwrap();
    FileIdentity {
        dev: meta.dev(),
        ino: meta.ino(),
    }
}

/// A link on Windows. To a folder it is a junction, which every account may make. To a file,
/// or to nothing, it is a symbolic link to a file, which needs a right that an account without
/// administrator rights has only with Developer Mode switched on.
#[cfg(windows)]
pub(super) fn symlink<P: AsRef<Path>, Q: AsRef<Path>>(target: P, link: Q) -> io::Result<()> {
    let (target, link) = (target.as_ref(), link.as_ref());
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
        std::os::windows::fs::symlink_file(target, link).map_err(|e| {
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
pub(super) fn remove_link(link: &Path) -> io::Result<()> {
    if cfg!(windows) && std::fs::metadata(link).is_ok_and(|m| m.is_dir()) {
        std::fs::remove_dir(link)
    } else {
        std::fs::remove_file(link)
    }
}

/// `mklink` reads a forward slash as the start of a switch.
#[cfg(windows)]
fn backslashes(path: &Path) -> std::path::PathBuf {
    path.to_string_lossy().replace('/', "\\").into()
}

/// Windows has no socket file that a test could make. The name stays free.
#[cfg(windows)]
pub(super) fn socket_at(_tmp: &Path, _path: &Path) {}

/// The identity as the code under test sees it: the sandbox the path lies in is opened and
/// asked. (The standard library gives no file index on Windows.)
#[cfg(windows)]
pub(super) fn identity_of(path: &Path) -> FileIdentity {
    use spidercleaner_core::RelPath;
    use spidercleaner_fsops::{FsRoot, SANDBOX_MARKER};
    let top = path
        .ancestors()
        .find(|dir| dir.join(SANDBOX_MARKER).is_file())
        .expect("the path lies in a sandbox");
    let below = path.strip_prefix(top).unwrap();
    let rel = RelPath::new(
        below
            .components()
            .map(|c| c.as_os_str().to_str().unwrap().to_owned()),
    )
    .unwrap();
    FsRoot::open_sandbox(top)
        .unwrap()
        .stat(&rel)
        .unwrap()
        .identity
}
