//! The `system` mode: the engine on this computer, with the adapter of its system.
//! **Compiled only into release builds.**
//!
//! `lib.rs` declares this module with `#[cfg(not(debug_assertions))]`, so a debug build does
//! not contain it and cannot name it. It is the only file of the app that asks for a permit
//! for real folders and that names a `real` module of an adapter crate. The gate decides
//! before anything is opened: without a `RealRoots` permit (a release build under the released
//! identifier) this file opens nothing and creates nothing.
//!
//! ```text
//! ~                                   the root of the engine (the profile folder on Windows)
//!   <data folder>/                    engine.lock, spidercleaner.db, recovery/
//! ```
//!
//! | System | Data folder |
//! | --- | --- |
//! | macOS | `~/Library/Application Support/io.spidercleaner.desktop/data` |
//! | Linux | `~/.local/share/io.spidercleaner.desktop/data` |
//! | Windows | `%LOCALAPPDATA%\io.spidercleaner.desktop\data` |
//!
//! The data folder must lie below the home folder: the engine reaches it by handle from its
//! root, and the recovery folder must be on the volume of the home folder. If it does not (a
//! data folder that was moved elsewhere), nothing is opened and the window says so.

use crate::core_state::SystemDirs;
use crate::dto::UnavailableReason;
use crate::sample::{Opened, fs_refusal, open_refusal};
use spidercleaner_core::{BuildSafety, Clock, MutationPermit, ObjectKind, Platform, RelPath};
use spidercleaner_engine::{Engine, EngineConfig, EnginePorts};
use spidercleaner_fsops::{FsError, FsRoot};
use spidercleaner_platform::{PlatformAdapter, PlatformError};
use std::path::Path;
use std::sync::Arc;

/// The data folder as a path below the home folder. `None` when it is not below it, is the
/// home folder itself, or has a name that cannot be part of such a path.
pub fn data_below_home(home: &Path, data: &Path) -> Option<RelPath> {
    if !home.is_absolute() || !data.is_absolute() {
        return None;
    }
    let below = data.strip_prefix(home).ok()?;
    let mut names = Vec::new();
    for part in below.components() {
        match part {
            std::path::Component::Normal(name) => names.push(name.to_str()?.to_owned()),
            // "..", ".", a second root or a drive letter: not a path below the home folder.
            _ => return None,
        }
    }
    let rel = RelPath::new(names).ok()?;
    (!rel.is_root()).then_some(rel)
}

#[cfg(target_os = "macos")]
fn open_adapter(
    home: Arc<FsRoot>,
    permit: &MutationPermit,
    clock: Arc<dyn Clock>,
) -> Result<Arc<dyn PlatformAdapter>, PlatformError> {
    spidercleaner_adapter_macos::real::open(home, permit, clock)
}

#[cfg(target_os = "linux")]
fn open_adapter(
    home: Arc<FsRoot>,
    permit: &MutationPermit,
    clock: Arc<dyn Clock>,
) -> Result<Arc<dyn PlatformAdapter>, PlatformError> {
    spidercleaner_adapter_linux::real::open(home, permit, clock)
}

#[cfg(target_os = "windows")]
fn open_adapter(
    home: Arc<FsRoot>,
    permit: &MutationPermit,
    clock: Arc<dyn Clock>,
) -> Result<Arc<dyn PlatformAdapter>, PlatformError> {
    spidercleaner_adapter_windows::real::open(home, permit, clock)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
fn open_adapter(
    _home: Arc<FsRoot>,
    _permit: &MutationPermit,
    _clock: Arc<dyn Clock>,
) -> Result<Arc<dyn PlatformAdapter>, PlatformError> {
    Err(PlatformError::NotImplemented)
}

/// Opens the engine on this computer.
///
/// 1. The gate: a `RealRoots` permit, or nothing happens (`NoAdapter`).
/// 2. The home folder is opened as the root. Everything below it is reached by handle.
/// 3. The adapter of this system is opened. It reads nothing yet.
/// 4. The levels of the data folder that are missing are created through the root.
/// 5. The engine opens there and brings unfinished work to a known state. When it cannot
///    because the disk is full, the reason is `DiskFull`, not the general `OpenFailed`.
pub fn open(
    safety: &BuildSafety,
    platform: Platform,
    dirs: &SystemDirs,
    ports: EnginePorts,
) -> Result<Opened, UnavailableReason> {
    let failed = UnavailableReason::OpenFailed;
    let permit = safety
        .real_roots_permit()
        .map_err(|_| UnavailableReason::NoAdapter)?;
    let data = data_below_home(&dirs.home, &dirs.data).ok_or(failed)?;
    // A home folder that is reached through a link is opened where it really is. Windows
    // would write such a path in a form no person reads (`\\?\C:\...`), and its profile
    // folder is not a link.
    let home_dir = if cfg!(unix) {
        std::fs::canonicalize(&dirs.home).map_err(|_| failed)?
    } else {
        dirs.home.clone()
    };
    let home = Arc::new(FsRoot::open_real(&home_dir, &permit).map_err(|e| match e {
        // Not "nothing found": the app says that this setup is not supported.
        FsError::NotLocal => UnavailableReason::HomeNotLocal,
        _ => failed,
    })?);
    let adapter = match open_adapter(Arc::clone(&home), &permit, Arc::clone(&ports.clock)) {
        Ok(adapter) => adapter,
        Err(PlatformError::NotImplemented) => return Err(UnavailableReason::NoAdapter),
        Err(_) => return Err(failed),
    };
    // The engine creates its own folder. The levels above it are created here, through the
    // root and with the permit, never by path.
    let mut walked = RelPath::root();
    let levels = data.components();
    for name in &levels[..levels.len().saturating_sub(1)] {
        walked = walked.join(name).map_err(|_| failed)?;
        match home.stat(&walked) {
            Ok(stat) if stat.kind == ObjectKind::Directory => {}
            Ok(_) => return Err(failed),
            Err(FsError::NotFound) => {
                // A disk without room for a folder is named as full, like the engine's own
                // refusal below.
                home.create_private_dir(&permit, &walked)
                    .map_err(|e| fs_refusal(e, failed))?;
            }
            Err(_) => return Err(failed),
        }
    }
    // A full disk gets its own reason: the window then says to free space and start again.
    let engine = Engine::open(EngineConfig::new(data), Arc::clone(&adapter), permit, ports)
        .map_err(|e| open_refusal(&e, failed))?;
    Ok(Opened {
        dir: home_dir,
        platform,
        adapter,
        fixture: None,
        engine,
    })
}

#[cfg(test)]
mod tests;
