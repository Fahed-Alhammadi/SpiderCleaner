//! The one crate of SpiderCleaner that may call Windows directly.
//!
//! What is here, and nothing else:
//!
//! - [`cmdline`]: writing one command line from separated arguments. Plain code, built and
//!   tested on every system.
//! - `start` (Windows only): starting one uninstaller with the rights this process has, in a
//!   way that lets the uninstaller ask for more by itself through the system's own prompt.
//! - `Started::poll` (Windows only): a look whether that program and everything it started
//!   have ended. The program is put into a Job Object before it runs, so a copy it makes of
//!   itself in the temp folder is seen too.
//! - `system_directory` (Windows only): where `msiexec.exe` is, asked from Windows.
//! - `is_elevated` (Windows only): whether this process runs with administrator rights.
//! - `drive_is_remote` (Windows only): whether a drive letter stands for a network share.
//! - `msi_contexts` (Windows only): for whom Windows Installer has a product, asked from
//!   Windows Installer itself. It only reads.
//! - `icon_rgba` (Windows only): the picture of one icon in one file, as plain points. The
//!   file is read as data and never run, and nothing is written.
//! - `fs` (Windows only, every build): file operations by handle for `spidercleaner-fsops`.
//!   Opening one name inside an opened folder without following a link, asking what an opened
//!   object is, one rename that never replaces, and removing one opened object. No function
//!   there takes a path.
//!
//! Rules of this crate:
//!
//! - It makes no decision, and of SpiderCleaner's crates it knows only `core`, for the permit.
//!   It gets a program path and separated arguments. It never gets an uninstall string, never starts a shell
//!   by itself and never uses the "runas" action. The only thing it can delete is one object
//!   whose open handle its caller hands to `fs::delete`.
//! - It never stops what it started. Dropping a `Started` closes handles and nothing else.
//! - `unsafe` is denied for the crate and allowed only inside the two modules that call
//!   Windows (`sys` and `fs`). Every block there holds one call and has a `SAFETY` comment. The
//!   safe functions around it are the whole public surface.
//! - The registry is read with the `windows-registry` crate, which needs no `unsafe` here, so
//!   that code is in the adapter crate and not in this one.
//!
//! - **The start of a program exists only in a release build for Windows.** A debug build has
//!   [`cmdline`] and, on Windows, `fs`, so a development build has no function that could
//!   start a program. `fs` is part of a debug build because the test sandbox moves files too.
//!   It cannot open a folder by itself: it needs a handle, and the only way to a handle of a
//!   real folder is `FsRoot::open_real` of `spidercleaner-fsops`, which a debug build does not
//!   have.
//!
//! - **`start` takes a `MutationPermit` and works only with one for real folders.** So no
//!   build under another identifier than the released one can start a program through this
//!   crate, whoever calls it.
//!
//! The test below is the build rule. In a debug build, and on every other system, it must
//! fail to compile. In a release build for Windows the same lines must compile.
#![cfg_attr(not(spidercleaner_real_docs), doc = "```compile_fail")]
#![cfg_attr(spidercleaner_real_docs, doc = "```")]
//! // A debug build cannot name the start of a program.
//! #[allow(unused_imports)]
//! use spidercleaner_winsys::start;
//! ```
//!
//! The same rule for reading an icon. It changes nothing, but it reads a file of a real
//! application, and a debug build has no way to one.
#![cfg_attr(not(spidercleaner_real_docs), doc = "```compile_fail")]
#![cfg_attr(spidercleaner_real_docs, doc = "```")]
//! // A debug build cannot name the reading of an icon.
//! #[allow(unused_imports)]
//! use spidercleaner_winsys::icon_rgba;
//! ```
//!
//! This one compiles in every build. It shows that the failures above come from the missing
//! functions and not from a mistake in the tests themselves.
//!
//! ```
//! #[allow(unused_imports)]
//! use spidercleaner_winsys::cmdline::command_line;
//! ```

pub mod cmdline;

#[cfg(windows)]
#[allow(unsafe_code)]
pub mod fs;

#[cfg(all(windows, not(debug_assertions)))]
#[allow(unsafe_code)]
mod sys;

#[cfg(all(windows, not(debug_assertions)))]
pub use sys::{
    MsiContext, Progress, StartError, Started, drive_is_remote, icon_rgba, is_elevated,
    msi_contexts, start, system_directory,
};

// The permit is used only by the calls to Windows, which other systems do not have.
#[cfg(not(windows))]
use spidercleaner_core as _;
