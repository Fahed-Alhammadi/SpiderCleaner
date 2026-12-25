//! Every test works inside a temporary folder that it creates and that is removed afterwards.
//! The tests prepare and inspect that folder with `std::fs`. The code under test gets an
//! absolute path only to open the sandbox.

use crate::{
    EntryState, FailPoint, Failpoints, InjectedCrash, ItemOutcome, NoFailpoints, QuarantineRequest,
    Recovery, RecoveryError, RecoveryItem, object_now,
};
use compat::{identity_of, remove_link, socket_at, symlink};
use spidercleaner_core::{
    AppId, AppKey, BuildSafety, Category, Classification, Clock, DEV_IDENTIFIER, FileIdentity,
    Fingerprint, InstallSource, ItemId, JobId, MutationPermit, PlanId, PurgeContent, RelPath,
    Scope,
};
use spidercleaner_fsops::{FsRoot, TreeLimits};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

mod attacks;
mod compat;
mod crash;
mod journal_file;
mod kill;
mod rebuild;
mod restore;
mod round_trip;
mod skips;
mod volume;

/// The recovery folder of the tests, below the sandbox root.
const REC: &str = "data/recovery";
/// A made-up cache folder and a made-up settings file of a made-up application.
const DIR_OBJ: &str = "home/Library/Caches/com.example.notes";
const FILE_OBJ: &str = "home/Library/Preferences/com.example.notes.plist";

struct TestClock(AtomicU64);

impl Clock for TestClock {
    fn now_unix_ms(&self) -> u64 {
        self.0.fetch_add(1, Ordering::SeqCst)
    }
}

type Action = Box<dyn FnOnce() + Send>;

/// Failpoints for the tests: run an action when a point is passed, and stop at one point.
#[derive(Default)]
struct Script {
    crash: Option<FailPoint>,
    /// Kill the process for real instead of returning.
    abort: bool,
    hooks: Mutex<Vec<(FailPoint, Action)>>,
    seen: Mutex<Vec<FailPoint>>,
}

impl Script {
    fn new() -> Script {
        Script::default()
    }

    fn crash_at(point: FailPoint) -> Script {
        Script {
            crash: Some(point),
            ..Script::default()
        }
    }

    /// Runs `action` the first time `point` is passed.
    fn on(self, point: FailPoint, action: impl FnOnce() + Send + 'static) -> Script {
        self.hooks.lock().unwrap().push((point, Box::new(action)));
        self
    }

    fn seen(&self) -> Vec<FailPoint> {
        self.seen.lock().unwrap().clone()
    }
}

impl Failpoints for Script {
    fn hit(&self, point: FailPoint) -> Result<(), InjectedCrash> {
        self.seen.lock().unwrap().push(point);
        let due: Vec<Action> = {
            let mut hooks = self.hooks.lock().unwrap();
            let mut due = Vec::new();
            let mut index = 0;
            while index < hooks.len() {
                if hooks[index].0 == point {
                    due.push(hooks.remove(index).1);
                } else {
                    index += 1;
                }
            }
            due
        };
        for action in due {
            action();
        }
        if self.crash == Some(point) {
            if self.abort {
                die();
            }
            return Err(InjectedCrash);
        }
        Ok(())
    }
}

/// Ends the process on the spot: nothing is unwound and nothing is cleaned up. On Linux with
/// `abort`. On macOS and on Windows an abort makes the system write a crash report, so there
/// the process ends with `exit`, which runs no destructor of ours either.
fn die() -> ! {
    if cfg!(any(target_os = "macos", windows)) {
        std::process::exit(KILLED_EXIT_CODE)
    } else {
        std::process::abort()
    }
}

const KILLED_EXIT_CODE: i32 = 86;

struct Sb {
    root: Arc<FsRoot>,
    permit: MutationPermit,
    clock: Arc<TestClock>,
    /// The last field, so that it is dropped last: Windows removes a folder only when no
    /// handle below it is open any more, and the removal of a temporary folder fails silently.
    tmp: TempDir,
}

fn permit() -> MutationPermit {
    BuildSafety::current(DEV_IDENTIFIER).sandbox_permit()
}

/// The folders every test sandbox has.
fn lay_out(root: &Path) {
    for dir in [
        "home/Library/Caches",
        "home/Library/Preferences",
        "home/Library/Logs",
        "data",
    ] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
}

/// A sandbox in `<temp>/root`. `<temp>/outside` is a folder next to it that nothing may touch.
fn sandbox() -> Sb {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("root");
    fs::create_dir(&dir).unwrap();
    let outside = tmp.path().join("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("secret.txt"), b"do not touch").unwrap();
    let root = Arc::new(FsRoot::create_sandbox(&dir, &permit()).unwrap());
    lay_out(&dir);
    Sb {
        tmp,
        root,
        permit: permit(),
        clock: Arc::new(TestClock(AtomicU64::new(1_000))),
    }
}

fn rel(text: &str) -> RelPath {
    RelPath::parse(text).unwrap()
}

fn item(n: u128) -> ItemId {
    ItemId::from_u128(n)
}

fn job(n: u128) -> JobId {
    JobId::from_u128(n)
}

fn app() -> AppKey {
    AppKey {
        source: InstallSource::AppBundle,
        scope: Scope::CurrentUser,
        id: AppId::new("com.example.notes").unwrap(),
    }
}

/// How many entries [`make_tree`] makes. Windows has no socket file.
const TREE_ENTRIES: u64 = if cfg!(unix) { 9 } else { 8 };

/// A folder with files, a folder in it, a link to a file outside the sandbox, a link that
/// points nowhere and a socket.
fn make_tree(tmp: &Path, dir: &Path) {
    fs::create_dir_all(dir.join("sub/deeper")).unwrap();
    fs::write(dir.join("a.bin"), b"alpha").unwrap();
    fs::write(dir.join("sub/b.bin"), b"bravo bravo").unwrap();
    fs::write(dir.join("sub/deeper/c.bin"), b"").unwrap();
    symlink(tmp.join("outside/secret.txt"), dir.join("to-outside")).unwrap();
    symlink(tmp.join("outside"), dir.join("sub/to-outside-dir")).unwrap();
    symlink("nowhere", dir.join("dangling")).unwrap();
    socket_at(tmp, &dir.join("sub/socket"));
}

fn present(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

impl Sb {
    fn dir(&self) -> PathBuf {
        self.tmp.path().join("root")
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir().join(rel)
    }

    fn outside(&self) -> PathBuf {
        self.tmp.path().join("outside")
    }

    fn try_open_with(&self, fail: Arc<dyn Failpoints>) -> Result<Recovery, RecoveryError> {
        Recovery::open(
            self.root.clone(),
            &self.permit,
            &rel(REC),
            self.clock.clone(),
            fail,
        )
    }

    fn try_open(&self) -> Result<Recovery, RecoveryError> {
        self.try_open_with(Arc::new(NoFailpoints))
    }

    fn open(&self) -> Recovery {
        self.try_open().unwrap()
    }

    fn open_with(&self, script: &Arc<Script>) -> Recovery {
        self.try_open_with(script.clone()).unwrap()
    }

    fn file(&self, rel: &str, bytes: &[u8]) {
        fs::write(self.path(rel), bytes).unwrap();
    }

    fn tree(&self, rel: &str) {
        make_tree(self.tmp.path(), &self.path(rel));
    }

    fn present(&self, rel: &str) -> bool {
        present(&self.path(rel))
    }

    fn id(&self, rel: &str) -> FileIdentity {
        identity_of(&self.path(rel))
    }

    fn fp(&self, path: &str) -> Fingerprint {
        self.root
            .fingerprint(&rel(path), TreeLimits::default())
            .unwrap()
    }

    /// A request for the object at `path` as it is now.
    fn request(&self, n: u128, path: &str) -> QuarantineRequest {
        self.request_expecting(n, path, self.fp(path))
    }

    fn request_expecting(&self, n: u128, path: &str, expect: Fingerprint) -> QuarantineRequest {
        QuarantineRequest {
            item: item(n),
            job: job(7),
            plan: PlanId::from_u128(9),
            plan_digest: "ab".repeat(32).parse().unwrap(),
            app: app(),
            path: rel(path),
            category: Category::Cache,
            class: Classification::VerifiedTransient,
            expect,
        }
    }

    fn item_dir(&self, n: u128) -> String {
        format!("{REC}/items/{}", item(n))
    }

    fn object(&self, n: u128) -> String {
        format!("{}/object", self.item_dir(n))
    }

    fn journal(&self) -> PathBuf {
        self.path(REC).join("journal.jsonl")
    }

    fn journal_lines(&self) -> Vec<String> {
        match fs::read_to_string(self.journal()) {
            Ok(text) => text.lines().map(str::to_owned).collect(),
            Err(_) => Vec::new(),
        }
    }

    /// The states the journal went through, in order, for all items.
    fn journal_states(&self) -> Vec<String> {
        self.journal_lines()
            .iter()
            .map(|line| {
                let json = line.split('\t').next().unwrap();
                let value: serde_json::Value = serde_json::from_str(json).unwrap();
                value["state"].as_str().unwrap().to_owned()
            })
            .collect()
    }

    fn items_names(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.path(REC).join("items"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn outside_is_untouched(&self) {
        let names: Vec<_> = fs::read_dir(self.outside())
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names, ["secret.txt"]);
        assert_eq!(
            fs::read(self.outside().join("secret.txt")).unwrap(),
            b"do not touch"
        );
    }
}

/// A purge of item `n` as it was moved in.
fn purge(rec: &mut Recovery, sb: &Sb, n: u128, by: u128) -> Result<ItemOutcome, RecoveryError> {
    rec.purge(&sb.permit, item(n), job(by), &PurgeContent::AsRecorded)
}

/// What lies in the folder of item `n` now, as a plan to purge changed content records it.
fn found_now(sb: &Sb, n: u128) -> PurgeContent {
    let found = object_now(&sb.root, &rel(REC), item(n), TreeLimits::default()).unwrap();
    PurgeContent::Changed { found }
}

/// A purge of whatever lies in the folder of item `n` now: the second, explicit kind.
fn purge_changed(
    rec: &mut Recovery,
    sb: &Sb,
    n: u128,
    by: u128,
) -> Result<ItemOutcome, RecoveryError> {
    rec.purge(&sb.permit, item(n), job(by), &found_now(sb, n))
}

fn done(outcome: Result<ItemOutcome, RecoveryError>) -> RecoveryItem {
    match outcome {
        Ok(ItemOutcome::Done(item)) => item,
        other => panic!("expected Done, got {other:?}"),
    }
}

fn committed(outcome: Result<ItemOutcome, RecoveryError>) -> RecoveryItem {
    let item = done(outcome);
    assert_eq!(item.state, EntryState::Committed);
    item
}
