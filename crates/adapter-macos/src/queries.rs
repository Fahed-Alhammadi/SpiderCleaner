//! The parts of the questions to macOS that are plain code: what is asked, and how the answer
//! is read. They are here, and not in `real`, so that they are tested in every build against
//! scripted output and sandbox folders. `real` only joins them to the real system.
//!
//! Nothing here changes anything: every command goes through `CommandRunner::query`.

use crate::ports::TrashError;
use spidercleaner_core::{FileIdentity, ObjectKind, RelPath};
use spidercleaner_fsops::{FsError, FsRoot};
use spidercleaner_platform::{CommandEnd, CommandRunner, CommandSpec, QueryError};
use std::path::Path;

/// The system's own tool for the receipts of installer packages.
pub const PKGUTIL: &str = "/usr/sbin/pkgutil";

/// Where Homebrew keeps its casks: Apple silicon first, then Intel.
pub const CASKROOMS: [&str; 2] = ["/opt/homebrew/Caskroom", "/usr/local/Caskroom"];

/// True for a file name that can be an application bundle: it ends in `.app` (in any letter
/// case, as the usual file systems of macOS compare), has a name in front of that, and is not
/// hidden.
pub fn is_bundle_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() > 4 && bytes[0] != b'.' && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".app")
}

/// Asks `pkgutil --file-info` whether a receipt of an installer package names `bundle`.
///
/// `bundle` is the absolute path of the bundle. It is one argument of its own and starts with
/// `/`, so it can never be read as an option. Any answer that is not clearly understood is an
/// error, and the logic treats an error as "yes".
pub fn installed_by_package(runner: &dyn CommandRunner, bundle: &Path) -> Result<bool, QueryError> {
    let text = bundle
        .to_str()
        .filter(|text| bundle.is_absolute() && !text.chars().any(char::is_control))
        .ok_or_else(|| QueryError::Failed("the path of the bundle cannot be passed on".into()))?;
    let spec = CommandSpec::new(PKGUTIL, ["--file-info", text]);
    let output = runner
        .query(&spec)
        .map_err(|e| QueryError::Failed(format!("pkgutil could not be started: {e}")))?;
    if output.end != CommandEnd::Exited(0) {
        return Err(QueryError::Failed(format!(
            "pkgutil ended with {:?}",
            output.end
        )));
    }
    if output.truncated {
        return Err(QueryError::BadAnswer(
            "the answer of pkgutil was cut".into(),
        ));
    }
    parse_file_info(&output.stdout)
}

/// Reads the answer of `pkgutil --file-info`. It prints `volume:` and `path:` for every path,
/// and one block that starts with `pkgid:` for each package whose receipt names the path.
pub fn parse_file_info(stdout: &[u8]) -> Result<bool, QueryError> {
    let text = std::str::from_utf8(stdout)
        .map_err(|_| QueryError::BadAnswer("the answer of pkgutil is not text".into()))?;
    let mut saw_path = false;
    let mut saw_package = false;
    for line in text.lines() {
        match line.split_once(':').map(|(name, _)| name.trim()) {
            Some("path") => saw_path = true,
            Some("pkgid") => saw_package = true,
            _ => {}
        }
    }
    if saw_package {
        return Ok(true);
    }
    if saw_path {
        return Ok(false);
    }
    Err(QueryError::BadAnswer(
        "pkgutil did not name the path it was asked about".into(),
    ))
}

/// The file names (`Name.app`) Homebrew's casks stand for, read from an opened Caskroom:
/// `<cask>/<version>/Name.app`. Homebrew leaves a link of that name there when it moves the
/// application into an Applications folder. Only names are read: no link is followed.
pub fn cask_app_names(caskroom: &FsRoot) -> Result<Vec<String>, QueryError> {
    let mut names = Vec::new();
    for cask in folders(caskroom, &RelPath::root())? {
        for version in folders(caskroom, &cask)? {
            for (name, _) in list(caskroom, &version)? {
                if is_bundle_name(&name) {
                    names.push(name);
                }
            }
        }
    }
    names.sort();
    names.dedup();
    Ok(names)
}

/// The folders directly in `at` that are not hidden. Links are not folders.
fn folders(root: &FsRoot, at: &RelPath) -> Result<Vec<RelPath>, QueryError> {
    Ok(list(root, at)?
        .into_iter()
        .filter(|(name, kind)| *kind == ObjectKind::Directory && !name.starts_with('.'))
        .filter_map(|(name, _)| at.join(&name).ok())
        .collect())
}

fn list(root: &FsRoot, at: &RelPath) -> Result<Vec<(String, ObjectKind)>, QueryError> {
    match root.list_dir(at) {
        Ok(entries) => Ok(entries
            .into_iter()
            .map(|(name, stat)| (name, stat.kind))
            .collect()),
        // Gone since the folder above was listed.
        Err(FsError::NotFound) => Ok(Vec::new()),
        Err(FsError::PermissionDenied) => Err(QueryError::PermissionDenied),
        Err(e) => Err(QueryError::Failed(format!(
            "Homebrew's folder of casks could not be read: {e}"
        ))),
    }
}

/// What an error of the system's move to the Trash means. `domain` and `code` are the ones of
/// the `NSError`.
///
/// "No permission" (Cocoa 513 and 257, POSIX 1 and 13) is what the system answers when the
/// "App Management" permission is missing. The numbers are from Apple's documentation. They
/// were not seen in a run yet.
pub fn trash_error(domain: &str, code: i64) -> TrashError {
    match (domain, code) {
        ("NSCocoaErrorDomain", 513 | 257) | ("NSPOSIXErrorDomain", 1 | 13) => {
            TrashError::PermissionDenied
        }
        ("NSCocoaErrorDomain", 4 | 260) | ("NSPOSIXErrorDomain", 2) => TrashError::NotFound,
        _ => TrashError::Other {
            domain: crate::info::clean(domain, 100).unwrap_or_default(),
            code,
        },
    }
}

/// Compares the object the system put in the Trash with the one that was checked. `found` is
/// the identity of the object at the address the system returned, or `None` when it could not
/// be read there (the Trash is a protected folder). Unknown is not an error: the logic looks at
/// the application folder again anyway.
pub fn check_trashed(
    expect: FileIdentity,
    found: Option<FileIdentity>,
    trash_path: &str,
) -> Result<(), TrashError> {
    match found {
        Some(identity) if identity != expect => Err(TrashError::TrashedOther {
            trash_path: trash_path.to_owned(),
        }),
        _ => Ok(()),
    }
}

/// Whether a place has the only form a bundle of this adapter can have: one or two names, the
/// last one a bundle name. The binding refuses anything else before it asks the system.
pub fn is_bundle_place(path: &RelPath) -> bool {
    let names = path.components();
    match names {
        [bundle] => is_bundle_name(bundle),
        // A bundle inside a bundle is a part of another application, never an application
        // of its own.
        [folder, bundle] => !is_bundle_name(folder) && is_bundle_name(bundle),
        _ => false,
    }
}

/// True when an absolute path lies in a Trash: the user's (`~/.Trash`) or the one of another
/// volume (`/Volumes/X/.Trashes/501`). A bundle there is a removed one, not a second copy.
pub fn in_a_trash(path: &str) -> bool {
    path.split('/')
        .any(|name| name == ".Trash" || name == ".Trashes")
}

/// An application every Mac has in the system's register of applications: Finder. It is
/// asked along with every question about another identifier, as a control.
pub const CONTROL_IDENTIFIER: &str = "com.apple.finder";

/// Reads the answer of the system's register of applications (Launch Services).
///
/// The system's question has no error: it answers with an empty list both when no application
/// has the identifier and when the register cannot be asked (Apple's documentation of
/// `URLsForApplicationsWithBundleIdentifier` names only the first case). So the binding asks
/// the same register, in the same call, for [`CONTROL_IDENTIFIER`]. `control` is that answer as
/// the system gave it, and `named` is the answer for the identifier that was asked. A register
/// that does not even name Finder did not answer: that is an error, and the logic reads an
/// error as "there is another copy".
pub fn register_answer(control: &[String], named: Vec<String>) -> Result<Vec<String>, QueryError> {
    if control.is_empty() {
        return Err(QueryError::Failed(
            "the system's register of applications does not name Finder, so its answer proves nothing"
                .into(),
        ));
    }
    Ok(named)
}

/// Seconds since 1970 as the system gives them, as whole milliseconds. `None` for a number
/// that is not finite, is negative, or lies beyond the year 5000: that is no date.
pub fn whole_ms(seconds: f64) -> Option<u64> {
    const LAST: f64 = 95_617_584_000.0;
    if !seconds.is_finite() || !(0.0..LAST).contains(&seconds) {
        return None;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let ms = (seconds * 1000.0) as u64;
    Some(ms)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use spidercleaner_core::{BuildSafety, DEV_IDENTIFIER};
    use spidercleaner_platform::CommandOutput;
    use spidercleaner_platform::scripted::ScriptedRunner;

    const NO_PACKAGE: &str = "volume: /\npath: /Applications/Example Notes.app\n";
    const ONE_PACKAGE: &str = "volume: /\npath: /Applications/Example Tool.app\n\npkgid: com.example.tool.pkg\npkg-version: 3.1\ninstall-time: 1766534400\nuid: 0\ngid: 80\nmode: 40755\n";

    #[test]
    fn seconds_of_the_system_become_whole_milliseconds_or_nothing() {
        assert_eq!(whole_ms(0.0), Some(0));
        assert_eq!(whole_ms(1_798_100_000.25), Some(1_798_100_000_250));
        for bad in [
            -1.0,
            -0.001,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            1e12,
        ] {
            assert_eq!(whole_ms(bad), None, "{bad}");
        }
    }

    #[test]
    fn bundle_names() {
        for yes in ["Notes.app", "A.app", "Two Words.APP", "x.y.app"] {
            assert!(is_bundle_name(yes), "{yes}");
        }
        for no in [
            ".app",
            ".Hidden.app",
            "Notes",
            "Notes.app.zip",
            "app",
            "",
            "Notes.ap",
        ] {
            assert!(!is_bundle_name(no), "{no}");
        }
    }

    #[test]
    fn the_answer_of_pkgutil_is_read() {
        assert_eq!(parse_file_info(NO_PACKAGE.as_bytes()), Ok(false));
        assert_eq!(parse_file_info(ONE_PACKAGE.as_bytes()), Ok(true));
        for unclear in ["", "\n\n", "volume: /\n", "something else"] {
            assert!(
                matches!(
                    parse_file_info(unclear.as_bytes()),
                    Err(QueryError::BadAnswer(_))
                ),
                "{unclear:?}"
            );
        }
        assert!(matches!(
            parse_file_info(&[0xFF, 0xFE]),
            Err(QueryError::BadAnswer(_))
        ));
    }

    #[test]
    fn pkgutil_is_asked_with_one_fixed_command_and_never_through_act() {
        let runner = ScriptedRunner::new();
        let path = "/Applications/Example Notes.app";
        runner.once(
            PKGUTIL,
            &["--file-info", path],
            ScriptedRunner::ok(NO_PACKAGE),
        );
        assert_eq!(installed_by_package(&runner, Path::new(path)), Ok(false));
        let tool = "/Applications/Example Tool.app";
        runner.once(
            PKGUTIL,
            &["--file-info", tool],
            ScriptedRunner::ok(ONE_PACKAGE),
        );
        assert_eq!(installed_by_package(&runner, Path::new(tool)), Ok(true));
        let calls = runner.calls();
        assert_eq!(calls.len(), 2);
        assert!(runner.changing_calls().is_empty());
        assert_eq!(calls[0].program, Path::new("/usr/sbin/pkgutil"));
        assert_eq!(calls[0].args, ["--file-info", path]);
        assert_eq!(calls[0].env, [("LC_ALL".to_owned(), "C".to_owned())]);
    }

    #[test]
    fn an_answer_that_is_not_clear_is_an_error_and_never_a_no() {
        let runner = ScriptedRunner::new();
        let path = "/Applications/Example Notes.app";
        // Not scripted: the tool "could not be started".
        assert!(matches!(
            installed_by_package(&runner, Path::new(path)),
            Err(QueryError::Failed(_))
        ));
        runner.once(
            PKGUTIL,
            &["--file-info", path],
            ScriptedRunner::exit(1, NO_PACKAGE, "no"),
        );
        assert!(matches!(
            installed_by_package(&runner, Path::new(path)),
            Err(QueryError::Failed(_))
        ));
        for end in [CommandEnd::TimedOut, CommandEnd::Signalled] {
            runner.once(
                PKGUTIL,
                &["--file-info", path],
                CommandOutput {
                    end,
                    stdout: NO_PACKAGE.into(),
                    stderr: Vec::new(),
                    truncated: false,
                },
            );
            assert!(matches!(
                installed_by_package(&runner, Path::new(path)),
                Err(QueryError::Failed(_))
            ));
        }
        runner.once(
            PKGUTIL,
            &["--file-info", path],
            CommandOutput {
                end: CommandEnd::Exited(0),
                stdout: NO_PACKAGE.into(),
                stderr: Vec::new(),
                truncated: true,
            },
        );
        assert!(matches!(
            installed_by_package(&runner, Path::new(path)),
            Err(QueryError::BadAnswer(_))
        ));
    }

    #[test]
    fn a_path_that_could_be_misread_is_never_passed_on() {
        let runner = ScriptedRunner::new();
        for bad in ["Applications/X.app", "--pkgs", "/Applications/X\n.app", ""] {
            assert!(
                matches!(
                    installed_by_package(&runner, Path::new(bad)),
                    Err(QueryError::Failed(_))
                ),
                "{bad:?}"
            );
        }
        assert!(runner.calls().is_empty());
    }

    #[test]
    fn cask_names_come_from_the_caskroom_without_following_a_link() {
        let tmp = tempfile::tempdir().unwrap();
        let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
        let root = FsRoot::create_sandbox(tmp.path(), &permit).unwrap();
        assert_eq!(cask_app_names(&root), Ok(Vec::new()));

        let dir = |rel: &str| std::fs::create_dir_all(tmp.path().join(rel)).unwrap();
        // A link, as Homebrew leaves it. Its target does not exist here and is never read.
        dir("example-editor/4.2");
        std::os::unix::fs::symlink(
            "/Applications/Example Editor.app",
            tmp.path().join("example-editor/4.2/Example Editor.app"),
        )
        .unwrap();
        // An application that stayed in the Caskroom as a folder, in two versions.
        dir("example-player/1.0/Example Player.app/Contents");
        dir("example-player/1.1/Example Player.app/Contents");
        // A cask without an application, Homebrew's own records and a stray file.
        dir("example-font/2.0");
        std::fs::write(tmp.path().join("example-font/2.0/Example.ttf"), b"x").unwrap();
        dir("example-editor/.metadata/4.2/Hidden.app");
        dir(".hidden-cask/1.0/Hidden Too.app");
        std::fs::write(tmp.path().join("Loose.app"), b"x").unwrap();
        // A cask folder that is a link is not entered.
        dir("elsewhere/9/Elsewhere.app");
        std::fs::rename(tmp.path().join("elsewhere"), tmp.path().join(".elsewhere")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join(".elsewhere"), tmp.path().join("linked"))
            .unwrap();

        assert_eq!(
            cask_app_names(&root),
            Ok(vec![
                "Example Editor.app".to_owned(),
                "Example Player.app".to_owned()
            ])
        );
    }

    #[test]
    fn a_caskroom_that_cannot_be_read_is_an_error() {
        // A cask folder without read permission. Root reads everything, so the test says
        // nothing when it runs as root.
        use std::os::unix::fs::PermissionsExt as _;
        let tmp = tempfile::tempdir().unwrap();
        let permit = BuildSafety::current(DEV_IDENTIFIER).sandbox_permit();
        let root = FsRoot::create_sandbox(tmp.path(), &permit).unwrap();
        let closed = tmp.path().join("example-editor");
        std::fs::create_dir(&closed).unwrap();
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o000)).unwrap();
        let answer = cask_app_names(&root);
        std::fs::set_permissions(&closed, std::fs::Permissions::from_mode(0o700)).unwrap();
        if std::fs::read_dir(&closed).is_ok() && answer == Ok(Vec::new()) {
            // Root: the folder was readable all the time.
            if root.owner_uid(&RelPath::root()) == Ok(0) {
                println!("not checked: this test runs as root");
                return;
            }
        }
        assert_eq!(answer, Err(QueryError::PermissionDenied));
    }

    #[test]
    fn the_object_in_the_trash_is_compared_with_the_checked_one() {
        let checked = FileIdentity { dev: 1, ino: 10 };
        let other = FileIdentity { dev: 1, ino: 11 };
        assert_eq!(check_trashed(checked, Some(checked), "/t/A.app"), Ok(()));
        assert_eq!(check_trashed(checked, None, "/t/A.app"), Ok(()));
        assert_eq!(
            check_trashed(checked, Some(other), "/t/A.app"),
            Err(TrashError::TrashedOther {
                trash_path: "/t/A.app".into()
            })
        );
    }

    #[test]
    fn the_form_of_a_place() {
        for yes in ["Notes.app", "Utilities/Notes.app"] {
            assert!(is_bundle_place(&RelPath::parse(yes).unwrap()), "{yes}");
        }
        for no in [
            "",
            "Notes",
            "Notes.app/Contents",
            "a/b/Notes.app",
            "Notes.app/Inner.app/x",
            // A helper inside another application.
            "Notes.app/Inner.app",
            "NOTES.APP/Inner.app",
        ] {
            assert!(!is_bundle_place(&RelPath::parse(no).unwrap()), "{no}");
        }
    }

    #[test]
    fn a_path_in_a_trash() {
        for yes in [
            "/Users/someone/.Trash/Example Notes.app",
            "/Users/someone/.Trash/Folder/Example Notes.app",
            "/Volumes/Disk/.Trashes/501/Example Notes.app",
        ] {
            assert!(in_a_trash(yes), "{yes}");
        }
        for no in [
            "/Applications/Example Notes.app",
            "/Users/someone/Desktop/Example Notes.app",
            "/Users/someone/Trash/Example Notes.app",
            "/Users/someone/.Trash.old/Example Notes.app",
            "",
        ] {
            assert!(!in_a_trash(no), "{no}");
        }
    }

    #[test]
    fn a_register_that_does_not_name_finder_did_not_answer() {
        let finder = vec!["/System/Library/CoreServices/Finder.app".to_owned()];
        let twin = vec!["/Users/someone/Desktop/Example Notes.app".to_owned()];
        // The register answered: its list is passed on as it is, an empty one too.
        assert_eq!(register_answer(&finder, twin.clone()), Ok(twin.clone()));
        assert_eq!(register_answer(&finder, Vec::new()), Ok(Vec::new()));
        // It did not: "no application has this identifier" is not what an empty list means
        // then, whatever the other list holds.
        assert!(matches!(
            register_answer(&[], Vec::new()),
            Err(QueryError::Failed(_))
        ));
        assert!(matches!(
            register_answer(&[], twin),
            Err(QueryError::Failed(_))
        ));
        assert_eq!(CONTROL_IDENTIFIER, "com.apple.finder");
    }

    #[test]
    fn errors_of_the_move_to_the_trash() {
        assert_eq!(
            trash_error("NSCocoaErrorDomain", 513),
            TrashError::PermissionDenied
        );
        assert_eq!(
            trash_error("NSCocoaErrorDomain", 257),
            TrashError::PermissionDenied
        );
        assert_eq!(
            trash_error("NSPOSIXErrorDomain", 1),
            TrashError::PermissionDenied
        );
        assert_eq!(
            trash_error("NSPOSIXErrorDomain", 13),
            TrashError::PermissionDenied
        );
        assert_eq!(trash_error("NSCocoaErrorDomain", 4), TrashError::NotFound);
        assert_eq!(trash_error("NSCocoaErrorDomain", 260), TrashError::NotFound);
        assert_eq!(trash_error("NSPOSIXErrorDomain", 2), TrashError::NotFound);
        // The same number in another domain means something else.
        assert_eq!(
            trash_error("NSOSStatusErrorDomain", 513),
            TrashError::Other {
                domain: "NSOSStatusErrorDomain".into(),
                code: 513
            }
        );
        assert_eq!(
            trash_error("NSCocoaErrorDomain", 3328),
            TrashError::Other {
                domain: "NSCocoaErrorDomain".into(),
                code: 3328
            }
        );
    }
}
