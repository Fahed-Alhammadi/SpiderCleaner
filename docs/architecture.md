# Architecture

> **Status:** the six crates of sections 1 to 9 exist, with their tests, and the app runs the engine (section 12).
> A development build works on a made-up system in a test folder only. The adapters for macOS, Linux and Windows
> are written (section 13), and a release build under the released identifier runs the one of its system. What was
> really run on each system, and what was only compiled, is in 13.13. The sections 13.13 to 13.23 are records of
> 2026-12-25 from before the first push: where they say that there is no repository or that the macOS binding
> never ran, 13.24 says what came after. Version 0.1.0 is the first release. 13.25 is the author's test by hand
> of that release on a Mac in daily use: where an older section says that something on macOS stays for a test
> by hand, 13.25 says whether it was seen. 13.26 is the change of CI of 2026-12-26: where an older section says
> that CI runs every job on every push, or that the release counts only the run of a push, 13.26 is the later
> word. 13.27 (icons) and 13.28 (sizes) are what version 0.2.0 added, 13.29 (sort, install date) and
> the restart on macOS what 0.2.1 added. 0.2.2 corrected the icon reader on macOS: the icon of a bundle with
> its own `.icns` comes as a TIFF with 16-bit floats (macOS 27), which `adapter-macos/src/icon.rs` now reads
> next to 8 bits. The real test makes a dummy with its own icon for it (`support::give_icon`). 0.2.3 changed no
> code of the app: it brings `zbus` 5.19.2 and `zvariant` 5.15.2 (Linux). Nor did 0.2.4: `zbus` 5.19.3 and
> `field-offset` 0.3.8 (Linux).

The page is written for the people who work on the crates. Types and signatures in the code blocks are the contract
between crates. Anything not shown is private to its crate. Where the code grew beyond the first design, the section
says so under "As built".

## 1. Crates and who may depend on whom

| Crate | Folder | Holds | May depend on |
| --- | --- | --- | --- |
| `spidercleaner-core` | `crates/core` | Domain types and pure rules. No file access, no clock, no randomness. | nothing of ours |
| `spidercleaner-fsops` | `crates/fsops` | File operations inside one opened root: no link followed, nothing replaced. File identity. | core |
| `spidercleaner-recovery` | `crates/recovery` | Journal, manifests, quarantine, restore, purge, reconciliation. | core, fsops |
| `spidercleaner-storage` | `crates/storage` | The SQLite index. | core |
| `spidercleaner-platform` | `crates/platform` | The adapter trait and the fixture adapter (the made-up system). | core, fsops |
| `spidercleaner-engine` | `crates/engine` | The flows, jobs, the lock. The only crate that joins the others. | all of the above |
| `spidercleaner-adapter-macos`, `-linux`, `-windows` | `crates/adapter-*` | One adapter for a real system each (section 13): logic for every build, the binding (`real`) for a release build on its system. | core, fsops, platform (windows also winsys) |
| `spidercleaner-winsys` | `crates/winsys` | The one crate that may call Windows directly and the only one with `unsafe`: starting a program in a Job Object (section 13.7), and the file operations by handle for fsops (section 13.14). | core, for the permit |

`desktop/src-tauri` depends on the engine, on core for the types, on `platform` to build and open the fixture and
for what an adapter says about an application, and, only in `system_mode.rs` (release builds), on `fsops` and on
the adapter of the system it is built for (sections 12.1 and 13.4). `recovery`, `storage` and `platform` never depend on each other.

External crates (newest stable on 2026-12-24, looked up at crates.io; all MIT or Apache-2.0):

| Crate | Version | Used by | For |
| --- | --- | --- | --- |
| `cap-std`, `cap-fs-ext` | 4.0.3 | fsops (on Windows too, see 13.14) | Directory handles that cannot be left, `open_dir_nofollow`, device and inode numbers |
| `rustix` (feature `fs`) | 1.1.7 | fsops, `cfg(unix)` only | `renameat_with(NOREPLACE)`: `renameat2` on Linux, `renameatx_np(RENAME_EXCL)` on macOS; directory `fsync` |
| `sha2` | 0.11.3 | core, fsops, recovery | SHA-256 for the plan digest, tree digest and journal lines |
| `serde_json` | 1.0.157 | core and above | The canonical form of a plan, the journal, manifests |
| `rusqlite` (feature `bundled`) | 0.44.0 | storage | SQLite |
| `getrandom` | 0.4.4 | engine | Random 128-bit IDs |
| `tempfile` | 3.27.0 | tests only | Sandbox folders |

Checked with a throwaway crate on the Linux VM and once on macOS (APFS): a no-replace rename onto an existing name
fails with `AlreadyExists` on both, also for a name that differs only in case on macOS; a rename across volumes fails
with `CrossesDevices`; `open_dir_nofollow` on a link fails with `NotADirectory`; `cap-std` refuses `..` out of the
root. Two findings shape the design: a `cap-std` directory handle cannot be synced on Linux (it is opened as a path
handle), so fsops reopens `.` with `rustix::fs::openat` and calls `rustix::fs::fsync`; and `rustix::fs` does not exist
on Windows. The lock uses `std::fs::File::try_lock`. Migrations use a small runner of our own, no extra crate.

**No `unsafe`, with one exception.** `unsafe_code = "forbid"` stays for the workspace. `crates/winsys` has its own
lint table (`unsafe_code = "deny"`, every block one call with a `SAFETY` comment): it starts a program on Windows,
and it has the file operations that need a call to Windows itself. On Windows, fsops is a port of the Unix code
over `cap-std` and `cap-fs-ext`, without `unsafe` of its own. The move and the purge go through
`spidercleaner_winsys::fs`, by handle (13.14). Only `owner_uid` answers `Unsupported` there.

## 2. The safety gate

A development build must not be able to change a real application or a real user folder. Three things enforce it.

```rust
// crates/core/src/safety.rs (additions; BuildSafety::new stays pub(crate))
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermitScope { Sandbox, RealRoots }

/// Proof that a change is allowed. No public constructor, not Clone, not Default, not Deserialize.
#[derive(Debug)]
pub struct MutationPermit { scope: PermitScope }
impl MutationPermit { pub fn scope(&self) -> PermitScope; }

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SafetyError { #[error("this build may not act on real applications or folders")] RealRootsRefused }

impl BuildSafety {
    /// Every build gets this one. It is accepted only by a root that was opened as a sandbox.
    pub fn sandbox_permit(&self) -> MutationPermit;
    /// Only when `may_act_on_real_roots()` is true: a release build with the released identifier.
    pub fn real_roots_permit(&self) -> Result<MutationPermit, SafetyError>;
}
```

1. **The proof value.** Every function that changes something takes `&MutationPermit`. Only `BuildSafety` makes one.
2. **The root handle.** fsops has no function that takes an absolute path for an operation. Everything works on a
   `RelPath` below an opened `FsRoot`, one name at a time, by directory handle. A path cannot leave the root because
   there is no way to express one, not because a text prefix was compared. `FsRoot::open_sandbox` accepts only a
   folder that holds the marker file `.spidercleaner-sandbox`. A sandbox root accepts only a `Sandbox` permit and a
   real root only a `RealRoots` permit (`FsError::PermitMismatch` otherwise).
3. **The build.** `FsRoot::open_real`, the module `spidercleaner_platform::system` (the binding all real adapters
   share) and the module `real` of each adapter crate are compiled only with `#[cfg(not(debug_assertions))]`. A
   debug build therefore has no way to get a real root, no way to start a program of the system and no binding to
   one (section 13.2). The same holds for `spidercleaner_winsys::start` and for the app's own module
   `spidercleaner_lib::system_mode`. Tests that prove it: a `compile_fail` doc test for each of these seven names,
   a unit test that `adapter_kinds()` is `[Fixture]` in a debug build, and a test
   that a `Sandbox` permit is refused wherever a `RealRoots` permit is asked for. A debug build cannot get a
  `RealRoots` permit, so the test that a sandbox root refuses one is compiled only for `cargo test --release`; the
  table of mode and scope is tested in every build.

Real adapters are never tested on the developer's Mac: a local release build with the released identifier passes the
gate. The updater asks the same gate (section 12.10). The list of every condition with the test that proves it is
in 13.13.

## 3. `spidercleaner-core`: types at the boundaries

New modules next to the existing ones. All types derive `Debug, Clone, PartialEq, Eq` and serde unless said otherwise.
JSON names are kebab-case for enum values and camelCase for fields, as in the existing code.

```rust
// path.rs: a path below a root. Empty means the root itself.
pub struct RelPath(Vec<String>);            // serialised as an array of strings
impl RelPath {
    pub const MAX_COMPONENTS: usize = 64;
    pub fn root() -> Self;
    pub fn new<I: IntoIterator<Item = S>, S: Into<String>>(parts: I) -> Result<Self, PathError>;
    pub fn parse(slash_separated: &str) -> Result<Self, PathError>;
    pub fn components(&self) -> &[String];
    pub fn join(&self, name: &str) -> Result<Self, PathError>;
    pub fn parent(&self) -> Option<Self>;
    pub fn file_name(&self) -> Option<&str>;
    pub fn starts_with(&self, other: &RelPath) -> bool;      // whole components
}
// A component is refused when it is empty, ".", "..", longer than 255 bytes, or holds '/', '\\', NUL or a control
// character (`PathError`). Names that are not UTF-8 cannot be a RelPath: such an object is never acted on.
// Also there: `is_root()`, `Display` (names joined with '/'), `Ord` by names.

// identity.rs
pub struct FileIdentity { pub dev: u64, pub ino: u64 }       // Windows later: volume serial and file index
pub enum ObjectKind { File, Directory, Symlink, Other }
pub struct TreeSummary { pub digest: String, pub entries: u64, pub bytes: u64 }   // digest: 64 hex, section 5
pub struct Fingerprint {                                     // what an object was when it was reviewed
    pub identity: FileIdentity, pub kind: ObjectKind,
    pub size: u64, pub mtime_ns: i64,                        // compared for files only
    pub tree: Option<TreeSummary>,                           // directories only
}
impl Fingerprint { pub fn matches(&self, now: &Fingerprint) -> Result<(), SkipReason>; }

// ids.rs (as PlanId: 128 bits, 32 lowercase hex digits; `from_u128`, `as_u128`, `FromStr`, `IdError::NotAHexId`)
pub struct ItemId(u128); pub struct JobId(u128); pub struct CandidateId(u128); pub struct ScanId(u128);

// state.rs: the states and the only steps between them. The texts (`as_str`, `parse`) are the ones in the database.
pub enum PlanState { Ready, Executing, Finished, Expired, Discarded }
pub enum PlanEvent { Start, Expire, Discard, Finish }
impl PlanState { pub const fn next(self, event: PlanEvent) -> Result<PlanState, TransitionError>; }
pub enum JobState { Running, CancelRequested, Finished }
pub enum JobEvent { RequestCancel, Finish }
impl JobState { pub const fn next(self, event: JobEvent) -> Result<JobState, TransitionError>; }
pub enum JobOutcome { Completed, Partial, Failed, Skipped, Cancelled, Interrupted }   // Skipped: nothing done, nothing went wrong (13.17)

// ports.rs: what pure code needs from outside. Tests pass fixed ones.
pub trait Clock: Send + Sync { fn now_unix_ms(&self) -> u64; }
pub trait IdSource: Send + Sync { fn next_u128(&self) -> u128; }
#[derive(Clone, Default)] pub struct CancelToken(Arc<AtomicBool>);   // no serde
impl CancelToken { pub fn cancel(&self); pub fn is_cancelled(&self) -> bool; }

// app.rs
pub struct AppKey { pub source: InstallSource, pub scope: Scope, pub id: AppId }   // also Ord, Hash
pub enum BlockReason { SelfOrRuntime, SystemComponent, SecurityProduct, NeedsAdmin, UnsupportedSource, Running }
pub struct AppRecord { pub key: AppKey, pub name: String, pub version: Option<String>,
                       pub publisher: Option<String>, pub blockers: Vec<BlockReason>,
                       pub installed_for: Option<InstalledFor> }   // None: for whom key.scope says (13.18)
pub struct Inventory { pub generation: u64, pub taken_at_ms: u64, pub complete: bool, pub apps: Vec<AppRecord> }
impl Inventory { pub fn find(&self, key: &AppKey) -> Option<&AppRecord>; }
pub struct Preflight { pub app: AppRecord, pub inventory_generation: u64, pub blockers: Vec<BlockReason> }
pub enum NativeOutcome { Succeeded, Failed { exit_code: Option<i32>, message: String }, Cancelled, NeedsRestart }

// removal.rs: the only door to a leftover scan. Private fields, Serialize only, lives in memory only.
pub struct VerifiedRemoval { /* key, verified_at_ms, inventory_generation, installed_ids: a getter for each */ }
pub enum NotRemoved { NativeFailed, Cancelled, NeedsRestart, StillInstalled, InventoryIncomplete }
pub fn verify_removal(app: &AppKey, native: &NativeOutcome, after: &Inventory, now_ms: u64)
    -> Result<VerifiedRemoval, NotRemoved>;                  // `after` must be newer than the uninstall
// The function cannot see when `after` was taken: the caller reads a new inventory and passes it. Order of the
// checks: the native outcome, then `StillInstalled`, then `InventoryIncomplete`.

// candidate.rs
pub enum Category { Cache, Logs, Settings, Data }            // `ALL`, `root_kind()`
pub enum SkipReason { Missing, Stale, IsSymlink, SymlinkInPath, CrossVolume, CrossesMount, DestinationExists,
    ParentMissing, HardLinked, UnsupportedKind, TooLarge, InsideRecovery, PermissionDenied, Unsupported,
    InUse, ChangedDuringMove, Interrupted, Cancelled }
pub struct Candidate { pub id: CandidateId, pub place: Option<PlaceId>, pub path: RelPath, pub kind: ObjectKind,
    pub category: Category, pub evidence: Evidence, pub class: Classification,
    pub fingerprint: Option<Fingerprint>, pub blocked: Option<SkipReason> }
impl Candidate { pub fn selectable(&self) -> bool; pub fn preselected(&self) -> bool; }
pub struct LeftoverScan { pub id: ScanId, pub app: AppKey, pub taken_at_ms: u64, pub root: FileIdentity,
    pub candidates: Vec<Candidate> }
```

**Change to the existing table.** `Classification::preselected(bool)` is replaced by
`preselected(self, category: Category, recovery_supported: bool)`. It is true only for `VerifiedTransient` with
`Category::Cache`. Logs, settings and data are never preselected.

**`Candidate::selectable` does not trust the public fields.** It is true only when all of this holds: the class is a
verified one and is what `classify(&evidence)` gives; `place` names a row of the table in section 4 and `kind` and
`category` are the ones of that row; the kind is file or folder; there is a fingerprint of that same kind, with a tree
summary for a folder; nothing is `blocked`; the path is not the root. So until another source of proof is built, only a
hit of the exact-identifier table can be chosen.

**What `selectable` cannot check, and who does.** It does not know where the home folder is, so it cannot say that
`path` is the place the row gives. A candidate with every field in order and a wrong path would pass. Therefore:

- `Candidate` and `LeftoverScan` are `Serialize` only. They can be shown by the interface and cannot be read back
  from it (two `compile_fail` doctests in `candidate.rs`).
- The engine keeps each scan it made and plans a cleanup from its own copy, named by `ScanId` (section 9). What a
  caller holds is never read.
- The engine computes the one allowed path again, from the table, when it plans and right before each move
  (`scan::exact_place`, section 9).

JSON forms that are part of stored data: `PlanAction` is tagged with `"type"`, `NativeOutcome` with `"outcome"`.

## 4. The exact-identifier rule as data

```rust
// exact_id.rs
pub enum PlaceId { MacCaches, MacHttpStorages, MacWebKit, MacLogs, MacPreferences, MacSavedState, MacContainers,
                   MacApplicationSupport, FlatpakAppData }
pub enum NameForm { Id, IdWithSuffix(&'static str) }
pub struct ExactIdPlace { pub id: PlaceId, pub platform: Platform, pub sources: &'static [InstallSource],
    pub base: &'static [&'static str],      // below the user's home folder
    pub name: NameForm, pub kind: ObjectKind, pub category: Category }
pub fn places(platform: Platform) -> &'static [ExactIdPlace];
pub fn place(id: PlaceId) -> &'static ExactIdPlace;         // also `PlaceId::ALL`, `ExactIdPlace::expected_name`
pub fn id_qualifies(id: &AppId) -> bool;    // at least three parts separated by dots, none empty, each made only
                                            // of ASCII letters, digits, '-' and '_'. No spaces, no other letters.
pub enum NameMatch { Exact, CaseOnly, Extended, None }
pub fn match_name(place: &ExactIdPlace, id: &AppId, entry_name: &str) -> NameMatch;
pub fn other_owner(removed: &AppId, installed: &[AppId]) -> Option<AppId>;
pub fn evidence_for(place: &ExactIdPlace, removal: &VerifiedRemoval, name: NameMatch, inspected: bool,
                    extra: &[Contradiction]) -> Evidence;
```

| Place | Folder below home | Name | Kind | Category |
| --- | --- | --- | --- | --- |
| `MacCaches` | `Library/Caches` | `<id>` | folder | cache |
| `MacHttpStorages` | `Library/HTTPStorages` | `<id>` | folder | cache |
| `MacLogs` | `Library/Logs` | `<id>` | folder | logs |
| `MacPreferences` | `Library/Preferences` | `<id>.plist` | file | settings |
| `MacSavedState` | `Library/Saved Application State` | `<id>.savedState` | folder | settings |
| `MacWebKit` | `Library/WebKit` | `<id>` | folder | data |
| `MacContainers` | `Library/Containers` | `<id>` | folder | data |
| `MacApplicationSupport` | `Library/Application Support` | `<id>` | folder | data |
| `FlatpakAppData` | `.var/app` | `<id>` | folder | data |

| `WinInstallFolder` | `AppData/Local/Programs` | the path the adapter recorded | folder | data |
| `WinRoamingAppData` | `AppData/Roaming` | the application's or the publisher's name | folder | data |
| `WinLocalAppData` | `AppData/Local` | the application's or the publisher's name | folder | data |

macOS places apply to `AppBundle` apps, the Flatpak place to `Flatpak` apps, the Windows places to `UninstallEntry`
and `Msi` apps (not `Msix`). The table is the whole list: nothing is searched outside it. More rows need a test
each. The three rows of Windows are not named after the identifier, because Windows has none that names folders.
Section 13.14 says what makes a hit there and what it is worth.

- `Exact`: the entry name is byte for byte the expected name. Only this gives `IdentityProof::Authoritative`, and only
  when the removal is verified, `id_qualifies` is true, the row is one for the application's system and install
  source, and the entry kind is the one in the table. `evidence_for` cannot see the entry: the caller passes
  `inspected = false` for an entry of another kind (which makes it unknown), and `Candidate::selectable` compares the
  kind with the row again.
- `CaseOnly` (equal when letter case is ignored) and `Extended` (the identifier followed by `.`, `-`, `_` or a space
  and more text) give `IdentityProof::Supporting`: shown as uncertain, never selectable. Other names are not candidates.
- **No other owner.** `other_owner` compares in lower case. It returns an installed identifier that equals the removed
  one, or that starts with it (plain text prefix, so `com.example.notes` is blocked by an installed
  `com.example.notesync` and by `com.example.notes.helper`). A hit adds `Contradiction::OtherOwner`. The list of
  installed identifiers must come from a complete inventory taken after the uninstall; an incomplete one sets
  `inspection_complete = false`, which makes the candidate unknown.
- An entry that is a link, lies on another volume than the recovery folder, or is the recovery folder itself gets
  `LinkOrMount` or `ProtectedLocation` and is therefore protected.

## 5. Plans: canonical form, digest, states

```rust
// plan.rs
pub const PLAN_FORMAT: u32 = 1;
pub const PLAN_TTL_MS: u64 = 300_000;       // from creation to the start of execution
pub const MAX_ACTIONS: usize = 10_000;
pub enum PlanKind { Uninstall, Cleanup, Restore, Purge }
pub enum PlanAction {
    NativeUninstall { app: AppKey, version: Option<String> },
    Quarantine { item: ItemId, path: RelPath, category: Category, class: Classification, expect: Fingerprint },
    Restore { item: ItemId, to: RelPath, expect: Fingerprint },
    Purge { item: ItemId, expect: Fingerprint, content: PurgeContent },
}
/// What the user agreed to delete. JSON: `{"is":"as-recorded"}` or `{"is":"changed","found":..}`.
pub enum PurgeContent {
    AsRecorded,                                  // the object exactly as it was moved in (`expect`)
    Changed { found: Option<Fingerprint> },      // what lay in the item folder when the plan was made; `None`: nothing
}
pub struct PlanBody { pub format: u32, pub id: PlanId, pub kind: PlanKind, pub created_at_ms: u64,
    pub expires_at_ms: u64, pub platform: Platform, pub root: FileIdentity, pub app: Option<AppKey>,
    pub inventory_generation: Option<u64>, pub actions: Vec<PlanAction> }
pub struct PlanDigest(String);              // 64 lowercase hex digits
pub struct Plan { /* body, digest: private; no Deserialize, no setters */ }
impl Plan {
    pub fn seal(body: PlanBody) -> Result<Plan, PlanError>;
    pub fn from_stored(canonical: &[u8], digest: &PlanDigest) -> Result<Plan, PlanError>;
    pub fn body(&self) -> &PlanBody;  pub fn digest(&self) -> &PlanDigest;  pub fn canonical_bytes(&self) -> Vec<u8>;
    pub fn check_start(&self, presented: &PlanDigest, now_ms: u64) -> Result<(), PlanError>;
}
pub enum PlanError { Empty, TooManyActions, WrongActionForKind, NotSelectable, Unsorted, Overlap, BadExpiry,
    BadFormat, DigestMismatch, Expired, ClockWentBack }
```

- **Canonical form.** `serde_json::to_vec(&PlanBody)`: fields in the order declared above, no white space, `None` as
  `null`, numbers as plain integers. The body holds no map and no float, so there is one byte string per plan.
- **Digest.** SHA-256 over the bytes `spidercleaner-plan-v1\n` followed by the canonical form, as lowercase hex. A
  test compares one plan with its stored bytes and digest, so a change of the form cannot go unseen.
- **`seal` refuses** an unknown format, an empty or too long plan, actions of the wrong kind, a `Quarantine` whose
  class is not selectable, actions that are not sorted with no duplicate (cleanup by path, restore and purge by item;
  no item twice), two paths where one lies inside the other, and an expiry that is not `created_at_ms + PLAN_TTL_MS`.
  Also refused, added while building: an uninstall plan with more than one action or whose action names another
  application than `app`; a cleanup plan without `app`; an `app` from another system than `platform`
  (`WrongActionForKind`); a quarantine or restore of the root path, and a quarantine whose `expect` is a link, a
  special file or a folder without a tree summary (`NotSelectable`).
- **`from_stored`** checks the digest over the stored bytes first, then reads them, runs every check of `seal`, and
  refuses bytes that are not exactly the canonical form of what they say (`BadFormat`).
- **`check_start`** refuses a digest that differs, `now >= expires_at_ms`, and `now < created_at_ms`.

A plan exists only in the database. A plan that is not there cannot be run.

| Plan state | Event | Next state |
| --- | --- | --- |
| `ready` | start with the right digest, in time (one `UPDATE ... WHERE state = 'ready'`, one row) | `executing` |
| `ready` | start too late, or the start-up sweep finds it past its time | `expired` |
| `ready` | the user closes the confirmation | `discarded` |
| `executing` | all actions done | `finished` with `completed`, `partial`, `failed` or `cancelled` |
| `executing` | found at start-up (the process died) | `finished` with `interrupted`, after reconciliation |

No state leads back to `ready`. An executing plan never expires. Right before each action its object is looked at
again and compared with `expect` (identity, kind, size and time for a file, tree digest for a folder). A difference
skips that one action with `Stale`. Nothing is forced.

This holds for a purge too: `PurgeContent::AsRecorded` deletes only an object that still is `expect`, and
`PurgeContent::Changed` deletes only exactly what `found` describes. One exception is made on purpose, for a restore:
the top object must be the one that was moved in (identity and kind), but a change of what is inside it does not stop
the restore. It gives the user's own data back and replaces nothing. The action is then reported as done with the
note `changed-in-recovery`.

**Tree digest.** SHA-256 over `spidercleaner-tree-v1\n` and then one record per entry below the top folder, sorted
by the bytes of the relative path: `<kind letter> <size> <mtime_ns> <ino> <path length>:<path bytes>\n`. Kind letters
are `f`, `d`, `l`, `o`. Size and time are 0 for anything but a file. Links are recorded, never followed.

## 6. `spidercleaner-fsops`

```rust
pub enum RootMode { Sandbox, Real }
pub const SANDBOX_MARKER: &str = ".spidercleaner-sandbox";   // first line: "spidercleaner-sandbox v1"
pub struct FsRoot { /* cap_std::fs::Dir, identity, mode, display path */ }
pub struct ObjectStat { pub identity: FileIdentity, pub kind: ObjectKind, pub size: u64, pub mtime_ns: i64, pub nlink: u64 }
pub const SANDBOX_MARKER_LINE: &str = "spidercleaner-sandbox v1";
pub const MAX_LIST_ENTRIES: usize = 100_000;                 // `list_dir` gives TooLarge above it
pub const HARD_MAX_DEPTH: u32 = 100;                         // no walk goes deeper, whatever the limits say
pub struct TreeLimits { pub max_entries: u64, pub max_depth: u32 }           // default 200_000 and 64
pub struct TreeSnapshot { pub summary: TreeSummary, pub hard_linked_files: u64, pub other_kinds: u64 }

impl FsRoot {
    pub fn create_sandbox(empty_dir: &Path, permit: &MutationPermit) -> Result<FsRoot, FsError>;   // writes the marker
    pub fn open_sandbox(dir: &Path) -> Result<FsRoot, FsError>;              // NotASandbox without the marker
    #[cfg(not(debug_assertions))]                                            // release builds only, section 13.2
    pub fn open_real(dir: &Path, permit: &MutationPermit) -> Result<FsRoot, FsError>;
    pub fn owner_uid(&self, rel: &RelPath) -> Result<u32, FsError>;          // the object itself, no link followed
    pub fn mode(&self) -> RootMode;  pub fn identity(&self) -> FileIdentity;
    pub fn display_path(&self, rel: &RelPath) -> PathBuf;                    // for messages and SQLite only
    // reading: no permit
    pub fn stat(&self, rel: &RelPath) -> Result<ObjectStat, FsError>;        // the object itself, never its target
    pub fn identities_on_path(&self, rel: &RelPath) -> Result<Vec<FileIdentity>, FsError>;
    pub fn list_dir(&self, rel: &RelPath) -> Result<Vec<(String, ObjectStat)>, FsError>;   // sorted by name
    pub fn snapshot_tree(&self, rel: &RelPath, limits: TreeLimits) -> Result<TreeSnapshot, FsError>;
    pub fn fingerprint(&self, rel: &RelPath, limits: TreeLimits) -> Result<Fingerprint, FsError>;
    pub fn read_file(&self, rel: &RelPath, max_bytes: u64) -> Result<Vec<u8>, FsError>;
    // changing: permit checked against the mode first
    pub fn create_private_dir(&self, permit: &MutationPermit, rel: &RelPath) -> Result<FileIdentity, FsError>;
    pub fn write_new_file(&self, permit: &MutationPermit, rel: &RelPath, bytes: &[u8]) -> Result<(), FsError>;
    pub fn append_durable(&self, permit: &MutationPermit, rel: &RelPath, bytes: &[u8]) -> Result<(), FsError>;
    pub fn rename_noreplace(&self, permit: &MutationPermit, from: &RelPath, to: &RelPath,
                            expect: FileIdentity) -> Result<(), FsError>;
    pub fn open_private_dir(&self, permit: &MutationPermit, rel: &RelPath, marker: &str) -> Result<PrivateDir, FsError>;
}
/// A folder of our own that holds `marker`. The only place where anything can be deleted.
pub struct PrivateDir { /* handle, identity, path */ }
impl PrivateDir {
    pub fn identity(&self) -> FileIdentity;  pub fn path(&self) -> &RelPath;
    pub fn remove_tree(&self, permit: &MutationPermit, below: &RelPath) -> Result<(), FsError>;   // for a purge only
    pub fn remove_file(&self, permit: &MutationPermit, below: &RelPath) -> Result<(), FsError>;   // one regular file
    pub fn remove_empty_dir(&self, permit: &MutationPermit, below: &RelPath) -> Result<(), FsError>;   // NotEmpty otherwise
}
pub enum FsError { NotASandbox, PermitMismatch, NotFound, AlreadyExists, SymlinkInPath, NotADirectory, CrossVolume,
    IdentityChanged, TooLarge, NotEmpty, PermissionDenied, Unsupported,
    Io { op: &'static str, kind: std::io::ErrorKind } }
```

**As built**, two more functions:

- `FsRoot::open_lock_file(&permit, rel) -> Result<std::fs::File, FsError>` opens a regular file of our own for
  locking and creates it empty (`0600`) if it is not there. By handle, a link is refused. The engine's lock uses it.
- `PrivateDir::remove_tree` gives the owner all rights on each folder before it empties it, on the folder
  itself and never through a link (`give_owner_all_rights` in `unix.rs`). Without this a quarantined folder
  that holds a read-only or a closed folder could never be purged. The two systems need two ways:
  - **macOS** changes the rights of the name without following a link, in one call (`fchmodat` with
    "do not follow").
  - **Linux** refuses that call, so the first version of this step did nothing there and a purge as a normal
    user stopped with `PermissionDenied` (as root it passed, which is why the container never showed it). Now
    the folder is opened as a handle that needs no right on it and follows no link (`O_PATH`, `O_NOFOLLOW`,
    `O_DIRECTORY`). The handle must be the folder that was looked at (`IdentityChanged` if not). Only when the
    owner lacks a right, the mode is changed through the handle's own entry in `/proc/self/fd`, after
    `fstatfs` has said that this place is the real process table (`PROC_SUPER_MAGIC`). The other mode bits
    stay. Without `/proc` nothing is opened up, and the purge says why it could not empty the folder.
  A purge can still stop half way for another reason (a file of another owner, an immutable flag). Then the
  item is `NeedsAttention` with a part gone, as before.
- **Only a purge deletes a folder with what is in it.** `remove_tree` is called from one place, the purge of the
  object. Everything else that takes away something of our own uses `remove_file` (a regular file, anything else is
  `IdentityChanged`) and `remove_empty_dir` (plain `rmdir`: `NotEmpty` when the folder holds anything). So a folder
  that another program put something into cannot be taken along by a clean-up step.
- **`create_sandbox` takes the permit** like every other change, and only a sandbox permit (`PermitMismatch`
  otherwise). No changing function is left without one.
- **Test hooks.** `unix::hooks` (`Point::BetweenStatAndOpen`, `BeforeRename`, `BeforeRenameBack`) lets a test change
  the disk in the middle of one operation. It is compiled into this crate's tests, and into another crate's tests
  when that crate names the feature `test-hooks` in its dev-dependencies (the recovery crate does). The application
  never names it, so its build holds no hook.

`ObjectStat::size` and `mtime_ns` are zero for anything but a file. `list_dir` leaves out names that are not UTF-8
(they cannot be a `RelPath`); `snapshot_tree` counts and hashes them by their bytes. `open_private_dir` takes the
name of the marker file, wants it to be a regular file in the folder, and returns `NotASandbox` if it is not; the
caller reads what the marker says. `remove_tree` refuses the marker itself and stops with `CrossVolume` at a folder on
another volume. A path that is the root where a name is needed gives `Io { kind: InvalidInput }`. In the level count
of `TreeLimits`, what lies directly in the top folder is level 1.

Rules every function follows:

- **Walking.** For each component: read its status without following, refuse a link (`SymlinkInPath`), open it with
  `open_dir_nofollow`, and check that the opened handle has the identity just read. The last component is never opened
  for `stat` and `rename_noreplace`; it is addressed by name relative to its parent's handle.
- **`rename_noreplace`.** Both parents are opened by walking. The source must have the identity `expect`. Different
  device numbers of source and destination parent give `CrossVolume` before any call. Then one
  `renameat_with(.., RenameFlags::NOREPLACE)`. An existing destination gives `AlreadyExists`; `EXDEV` gives
  `CrossVolume`; a file system without the flag gives `Unsupported`. Afterwards the destination must have the
  identity `expect`. If not (the name was swapped between the check and the rename), it is renamed back the same way
  and `IdentityChanged` is returned. If it cannot be renamed back (the name was taken again), the foreign object
  stays at the destination and the error is `Io { op: "rename_back" }`: the caller must keep it and tell a person. Both parents are synced. There is no copy and no second method. A move of a
  folder into itself, or onto one of its own parents, is refused before anything is read.
- **`snapshot_tree`** stays on one device (`CrossVolume` if a child is a mount), follows nothing, counts regular files
  with more than one hard link and entries that are neither file, folder nor link.
- **Durable writes.** `write_new_file` creates exclusively, writes, syncs the file and its folder. `append_durable`
  appends and syncs. File sync is `File::sync_all` (a full flush on macOS). Folders are synced with plain `fsync`.
- New folders get mode `0700`, new files `0600`.

## 7. `spidercleaner-recovery`

### On disk

```text
<data folder>/                    0700. Sandbox: data/. Later: the app's own data folder of the user.
  engine.lock                     the lock of section 9
  spidercleaner.db                the index of section 8
  recovery/                       0700
    .spidercleaner-recovery       marker, first line "spidercleaner-recovery v1"
    reserve                       1 MiB that only keeps room for a purge on a full disk (as built, below)
    journal.jsonl                 append only
    items/<item id>/              0700, one per quarantined object
      manifest.json               written before the move
      object                      the file or folder itself, always under this name
```

The recovery folder is excluded from every scan by its identity, not by its path. An item lives on the volume of the
recovery folder. An object on another volume is skipped with `CrossVolume`.

**Journal.** One record per line: `<json>` TAB `<sha-256 of the json bytes, hex>` LF.
`{"v":1,"seq":12,"atMs":0,"item":"<32 hex>","job":"<32 hex>","state":"intended","by":"job","detail":{..}}`.
`seq` grows by one. `by` is `job` or `reconcile`; a record written by reconciliation has `"job":null`. The
`intended` record carries everything in the manifest. A last line without LF or with a wrong sum is a torn write and
is ignored. fsops cannot shorten a file, so the torn line stays: `open` adds the missing line feed, and the next
record takes the torn line's number. A bad line is accepted only when the numbering goes on without a gap after it.
Any other bad line, a gap in `seq` or an unknown `v` is `RecoveryError::JournalCorrupt`: nothing is changed until a
person has looked. The journal is read whole (at most 256 MiB) each time the recovery folder is opened.

**A damaged journal does not lock the user out.** The folder cannot be opened for changes, but
`read_manifest_index(root, dir)` lists the items from the manifests without a permit. When a person asks for it,
`set_damaged_journal_aside(root, permit, dir, clock)` renames the damaged file to `journal.corrupt-<time>.jsonl` in
the recovery folder (one rename that replaces nothing; a second one in the same millisecond gets `-1`, `-2`, ...).
The file is never deleted and never read again. `open` then starts a new journal, reconciliation lists every item
folder as an orphan, and `adopt_orphan` takes back each one whose manifest and object are whole. What only the
journal knew is lost: which items needed attention, and the records of what was restored or purged.

**Manifest** (`manifest.json`, `"v":1`): item, plan ID and digest, app key, category, class, root identity, original
`RelPath`, fingerprint, time. With the manifests alone the list of items can be rebuilt. The journal and the manifests
are the truth. The database is an index of them.

### Interface

```rust
pub enum FailPoint { AfterIntent, AfterManifest, AfterRename, AfterMovedRecord, AfterVerify, AfterRollbackRename,
    AfterRestoreIntent, AfterRestoreRename, AfterRestoredRecord, AfterPurgeIntent, DuringPurge, AfterPurgeRemove }
impl FailPoint { pub const ALL: [FailPoint; 12]; }
pub trait Failpoints: Send + Sync { fn hit(&self, point: FailPoint) -> Result<(), InjectedCrash>; }
pub struct NoFailpoints;                                   // the only one outside tests

pub enum EntryState { Intended, Moved, Committed, Skipped, RolledBack, RestoreIntended, Restored, PurgeIntended,
    Purged, NeedsAttention }
pub struct RecoveryItem { pub item: ItemId, pub state: EntryState, pub app: AppKey, pub category: Category,
    pub original: RelPath, pub fingerprint: Fingerprint, pub quarantined_at_ms: u64, pub plan: PlanId }
pub struct QuarantineRequest { pub item: ItemId, pub job: JobId, pub plan: PlanId, pub plan_digest: PlanDigest,
    pub app: AppKey, pub path: RelPath, pub category: Category, pub class: Classification, pub expect: Fingerprint }
pub enum ItemOutcome { Done(RecoveryItem), Skipped(SkipReason), RolledBack(SkipReason),
    RestoredChanged(RecoveryItem) }      // restored, and its content is not what was moved in
pub struct ReconcileReport { pub changed: Vec<(ItemId, EntryState, EntryState)>, pub needs_attention: Vec<ItemId> }

impl Recovery {
    pub fn open(root: Arc<FsRoot>, permit: &MutationPermit, dir: &RelPath, clock: Arc<dyn Clock>,
                fail: Arc<dyn Failpoints>) -> Result<Recovery, RecoveryError>;
    pub fn identity(&self) -> FileIdentity;
    pub fn reconcile(&mut self, permit: &MutationPermit) -> Result<ReconcileReport, RecoveryError>;
    pub fn quarantine(&mut self, permit: &MutationPermit, req: &QuarantineRequest) -> Result<ItemOutcome, RecoveryError>;
    pub fn restore(&mut self, permit: &MutationPermit, item: ItemId, job: JobId) -> Result<ItemOutcome, RecoveryError>;
    pub fn purge(&mut self, permit: &MutationPermit, item: ItemId, job: JobId, content: &PurgeContent)
                 -> Result<ItemOutcome, RecoveryError>;
    pub fn items(&self) -> Result<Vec<RecoveryItem>, RecoveryError>;      // from journal and manifests
}
pub enum RecoveryError { JournalCorrupt { line: u64 }, JournalWrite(FsError), NotRecoveryDir, UnknownItem,
    WrongState { state: EntryState }, Fs(FsError), InjectedCrash }
```

`Err` means the job must stop. A single object that cannot be moved is `Ok(ItemOutcome::Skipped(..))`.

**As built:**

- `ReconcileReport` has a third field, `orphans`: names in `items/` that no entry accounts for. Reconciliation also
  removes the empty item folder of an entry that has ended.
- More on `Recovery`: `state(item)`, `reason(item)`, `set_tree_limits`, `recheck(permit, item)` (a
  `NeedsAttention` item whose object is whole again becomes `Committed`), `items_from_manifests()` and
  `adopt_orphan(permit, item)` (an item folder with its manifest and its object exactly as the manifest says, unknown
  to the journal, is taken into the journal as `Committed`). The free function `read_items(root, dir)` reads the
  items without a permit, for a process that does not hold the lock. More free functions: `read_manifest_index`
  and `set_damaged_journal_aside` (above), and `object_now(root, dir, item, limits)`, which gives the fingerprint
  of what lies under the object's name in an item folder now (`None`: nothing). A plan to purge changed content
  records it.
- A quarantine that cannot roll back, and a purge that cannot delete everything, return `Done` with state
  `NeedsAttention`. A request whose class is not a verified one is skipped with `Unsupported`.
- `RecoveryError` is `Copy`. After a failed journal write or a failpoint the value refuses every further call.
- **Identities are read in the numbers of this session** (`struct Here` in `recovery.rs`). A manifest records
  a volume number and a file number. The file number is compared as it was written. A recorded volume
  number is never compared with a number of today: the system can give the same volume another one after a
  restart (device-mapper, btrfs, ZFS, disks found in another order). It is read as what it stood for, "the
  volume the recovery folder lies on", because a quarantine only ever takes an object of that volume (the
  rename refuses anything else). Every manifest that is read from disk (the journal at `Recovery::open`,
  `read_items`, the manifests in the item folders) passes `Here::read`, which writes today's number of the
  recovery folder's volume in its place. After that every comparison is the full one, volume and file number,
  against fresh values. An object under `items/<id>/object` that lies on another volume has another volume
  number than the recovery folder and never matches. The recorded root must have the same file number, and
  must lie on the recovery volume exactly when it did at record time; if not, the record matches nothing
  (`Stale`). The recovery folder is held open for the whole session. No file format changed. On Windows the
  effect is none: a volume serial number stays.
- **A marker that a crash cut off is finished** (`finish_torn_marker`, the first step of `Recovery::open`). If
  the folder's only entry is a regular file named `.spidercleaner-recovery` whose content is a beginning of
  the marker line (also nothing at all), the rest of the line is appended. Anything else is untouched and
  refused as before: other words, a second entry in the folder, a marker that is a link. A marker of the
  right length that a file system filled with zero bytes after a power cut is still refused.
- **The reserve.** `Recovery::keep_reserve` writes the file `reserve` (`RESERVE_BYTES`, 1,048,576 bytes
  without a pattern, so that a file system that compresses keeps real room). All or nothing: if the disk has
  no room for all of it, what was written is removed again. `Recovery::release_reserve` and the free function
  `release_reserve` (for a start, when nothing else can be opened yet) remove it with
  `PrivateDir::remove_file`, and only a regular file of that name. The engine keeps it at `Engine::open`
  and after an uninstall or a purge when there is room. It gives it back before every purge job, when
  sealing a purge or an uninstall plan answers "disk full" (`seal_freeing`), and when `Store::open` or the
  settle at start answers "disk full". A cleanup never uses it: a move frees nothing.
  **An uninstall gives it back on demand, not at its start** (`Session::write`, `reserve_on_demand`). The
  system's uninstaller runs in the middle of the job, for any length of time, and the disk can fill up
  meanwhile. The record that matters most is written after it: that the application is gone
  (`record_removed_app`), the action and the end of the job. So the reserve stays until a write of the job
  (or its settle) finds the disk full. Then it is removed and that write is tried once more. A failed write
  is rolled back by the database, so the second try starts from the same state. Without a reserve, or when
  1 MiB is not enough, the answer is "disk full". If that happens after the uninstaller ran, the
  application is gone and nothing could be written: the same state a process that died at that point
  leaves (the next start closes the job as interrupted, there is no proof and no cleanup). Tests:
  `an_uninstall_gives_the_reserve_back_only_when_a_write_finds_the_disk_full` and
  `the_reserve_is_whole_while_the_systems_uninstaller_runs` (`engine/src/engine/tests.rs`), and
  `an_uninstall_on_a_full_disk_is_honest_and_leaves_everything_whole` on a real small volume.
  **Only an engine that holds the lock gives it back**, because the file belongs to every engine on this
  data folder and so to the one that is at work. At a start `open_store` asks for the lock without waiting
  (`try_acquire`) and holds it during the removal. When another engine holds it, the file stays and the
  database is tried once more, so the start answers "disk full" by itself. The retry after the settle and
  `seal_freeing` go through `Engine::give_reserve_back`, which takes both locks without waiting: `Busy`
  leads to the read-only start for the settle, and for a plan the answer stays "disk full". A single engine
  does what it did before. Tests: `a_start_on_a_full_disk_gives_the_reserve_back_only_with_the_lock`,
  `the_reserve_is_not_given_back_while_a_job_runs_elsewhere` (`engine/src/engine/tests.rs`, the full disk
  is played), and `a_second_start_on_a_full_disk_leaves_the_reserve_while_the_lock_is_held` on a real small
  volume (`tests/e2e/review.rs`).
- A purge deletes the object first (`remove_tree`), then the manifest and the empty item folder. `DuringPurge` lies
  between the two. If anything else lies in the item folder, the folder stays with it, the entry is `purged`, and
  the folder is listed as an orphan.
- **An item folder is never removed with something in it, except its object by a purge.** Every other step (a
  skipped move, a rollback, a restore, reconciliation, the sweep of ended entries) looks into the folder first and
  removes it only when it holds nothing but `manifest.json`. Otherwise it is left exactly as it is, manifest
  included.

### One quarantine, in order

1. Fingerprint the object now and compare with `expect`. Different: `Skipped(Stale)`. A link: `IsSymlink`. A hard-linked
   file, or a folder that holds one: `HardLinked`. A device or other special file at the top: `UnsupportedKind`. Links,
   sockets and pipes inside a folder are recorded and move with it as they are.
2. Append `intended`, synced. (`AfterIntent`)
3. Create `items/<id>/` and write the manifest. (`AfterManifest`)
4. `rename_noreplace(path, items/<id>/object, expect.identity)`. One rename, also for a folder. On `CrossVolume`,
   `AlreadyExists`, `Unsupported` or `IdentityChanged`: append `skipped`, remove the item folder (manifest, then the
   empty folder). (`AfterRename`) If the rename took another object than the reviewed one and could not put it back
   (`rename_back`), that object lies in the item folder. It is kept: append `needs-attention`, leave the folder, and
   return the error. It was never reviewed, so it is never deleted here.
5. Append `moved`. (`AfterMovedRecord`)
6. Fingerprint `object` inside the recovery folder and compare with what step 1 saw. (`AfterVerify`)
7. Equal: append `committed`. Different (something was added or changed between step 1 and step 4): rename it back
   to the original place, no replace (`AfterRollbackRename`), append `rolled-back`. If it cannot go back, append
   `needs-attention` and leave it where it is.

**Restore:** state must be `committed` or `needs-attention`; the top object under `object` must be the one that was
moved in (identity and kind: `Stale` otherwise, `Missing` when nothing is there); the destination is the recorded
original path in the root with the recorded identity; its parent must exist and is reached without a link; append
`restore-intended`; `rename_noreplace`; an existing destination or missing parent appends the state the item had
before and returns `Skipped`; else append `restored` and remove the item folder. When what is inside the object is
not what the manifest says (a file browser wrote `.DS_Store` into it, or a purge stopped half way), the restore
still happens and the result is `RestoredChanged`.

**Purge:** the state must be `committed` or `needs-attention`. First the object is looked at and compared with what
the plan says the user confirmed (`PurgeContent`): `AsRecorded` needs a `committed` item whose object is exactly the
manifest's fingerprint; `Changed { found }` needs exactly `found` under the object's name (nothing, for `None`).
Anything else is `Skipped(Stale)` and no record is written. Then append `purge-intended`, remove the object with
`PrivateDir::remove_tree`, remove the manifest and the empty folder, append `purged`. A purged item cannot come back.

### States of a journal entry

| From | Record appended | To |
| --- | --- | --- |
| (none) | `intended` | `Intended` |
| `Intended` | `moved` / `skipped` / `needs-attention` | `Moved` / `Skipped` (end) / `NeedsAttention` |
| `Moved` | `committed` / `rolled-back` / `needs-attention` | `Committed` / `RolledBack` (end) / `NeedsAttention` |
| `Committed` | `restore-intended` / `purge-intended` | `RestoreIntended` / `PurgeIntended` |
| `RestoreIntended` | `restored` / `committed` / `needs-attention` | `Restored` (end) / `Committed` / `NeedsAttention` |
| `PurgeIntended` | `purged` / `needs-attention` | `Purged` (end) / `NeedsAttention` |
| `NeedsAttention` | `purge-intended`, `restore-intended`, `committed` (after a later check found it whole) | as named |

### Reconciliation after a crash

Run at start, under the lock, before any job. For each entry whose last state is not an end state and not
`Committed`, look at two places: **Q**, `items/<id>/object`, and **O**, the original path. Each is `none`, `ours`
(the identity in the journal) or `other`. Rename keeps the identity, so `ours` cannot be in both places.

| Last state | Q | O | Action | New state |
| --- | --- | --- | --- | --- |
| `Intended` | none | ours | The move never happened. Remove the item folder. | `Skipped(Interrupted)` |
| `Intended` | none | none or other | Nothing of ours is left to move. Remove the item folder. | `Skipped(Missing)` |
| `Intended`, `Moved` | ours | any | Do step 6. Equal: keep. Different: step 7. | `Committed`, `RolledBack` or `NeedsAttention` |
| `Moved` | none | ours | A rollback was finished but not recorded. | `RolledBack(Interrupted)` |
| `Moved` | none | none or other | The object is in neither place. Touch nothing. | `NeedsAttention` |
| any | other | any | Something foreign is in the item folder. Touch nothing. | `NeedsAttention` |
| `RestoreIntended` | ours | any | The restore never happened. The object says what the item is. | `Committed` if whole, else `NeedsAttention` |
| `RestoreIntended` | none | ours | The restore happened. Remove the item folder. | `Restored` |
| `RestoreIntended` | none | none or other | Touch nothing. | `NeedsAttention` |
| `PurgeIntended` | none | any | The purge finished. Remove what is left of the item folder. | `Purged` |
| `PurgeIntended` | ours or part of it | any | Do not go on deleting by ourselves. | `NeedsAttention` |

Every action appends its own record with `"by":"reconcile"`. An `Intended` entry whose object is found in the
recovery folder gets `moved` first, so the table of states holds. Nothing is replayed from the journal: each decision is
made from what is on disk now. Running reconciliation twice changes nothing the second time. Item folders that no
journal entry names are listed in the report (`orphans`) and left alone by the recovery crate. The engine then asks
`adopt_orphan` for each one that has an item ID as its name (section 9).

## 8. `spidercleaner-storage`

SQLite in `spidercleaner.db` with `journal_mode = WAL`, `synchronous = FULL`, `foreign_keys = ON`,
`busy_timeout = 5000`. The schema version is `PRAGMA user_version`. Each migration runs in one transaction together
with the version change. A database newer than the program gives `StoreError::SchemaTooNew` and is not opened. IDs and
digests are stored as their hex text, times as milliseconds since 1970.

```sql
-- migration 1
CREATE TABLE plan (id TEXT PRIMARY KEY, kind TEXT NOT NULL, digest TEXT NOT NULL, canonical BLOB NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('ready','executing','finished','expired','discarded')),
  outcome TEXT, created_at_ms INTEGER NOT NULL, expires_at_ms INTEGER NOT NULL, started_at_ms INTEGER,
  finished_at_ms INTEGER, job_id TEXT) STRICT;
CREATE TABLE job (id TEXT PRIMARY KEY, kind TEXT NOT NULL, plan_id TEXT REFERENCES plan(id),
  state TEXT NOT NULL CHECK (state IN ('running','cancel-requested','finished')), stage TEXT, outcome TEXT,
  started_at_ms INTEGER NOT NULL, finished_at_ms INTEGER) STRICT;
CREATE TABLE action_result (job_id TEXT NOT NULL REFERENCES job(id), idx INTEGER NOT NULL, action TEXT NOT NULL,
  result TEXT NOT NULL, reason TEXT, item_id TEXT, PRIMARY KEY (job_id, idx)) STRICT;
CREATE TABLE recovery_item (item_id TEXT PRIMARY KEY, state TEXT NOT NULL, app_source TEXT NOT NULL,
  app_scope TEXT NOT NULL, app_id TEXT NOT NULL, category TEXT NOT NULL, original_path TEXT NOT NULL,
  bytes INTEGER NOT NULL, entries INTEGER NOT NULL, quarantined_at_ms INTEGER NOT NULL, plan_id TEXT NOT NULL) STRICT;
CREATE TABLE removed_app (source TEXT NOT NULL, scope TEXT NOT NULL, app_id TEXT NOT NULL, name TEXT NOT NULL,
  version TEXT, verified_at_ms INTEGER NOT NULL, job_id TEXT NOT NULL, PRIMARY KEY (source, scope, app_id, job_id)) STRICT;
CREATE INDEX job_started ON job (started_at_ms);
```

`recovery_item.plan_id` and `removed_app.job_id` are not foreign keys: history may be pruned, items may not.

```rust
impl Store {
    pub fn open(path: &Path) -> Result<Store, StoreError>;  pub fn open_in_memory() -> Result<Store, StoreError>;
    pub fn insert_plan(&mut self, plan: &Plan) -> Result<(), StoreError>;
    pub fn load_plan(&self, id: PlanId) -> Result<Option<(Plan, PlanState)>, StoreError>;   // through Plan::from_stored
    pub fn begin_plan(&mut self, id: PlanId, job: JobId, now_ms: u64) -> Result<(), StoreError>; // PlanNotReady else
    pub fn finish_plan(&mut self, id: PlanId, outcome: JobOutcome, now_ms: u64) -> Result<(), StoreError>;
    pub fn discard_plan(&mut self, id: PlanId) -> Result<(), StoreError>;
    pub fn expire_plans(&mut self, now_ms: u64) -> Result<u32, StoreError>;
    pub fn insert_job(&mut self, job: &JobRow) -> Result<(), StoreError>;
    pub fn set_job_state(&mut self, id: JobId, state: JobState, stage: Option<&str>) -> Result<(), StoreError>;
    pub fn finish_job(&mut self, id: JobId, outcome: JobOutcome, now_ms: u64) -> Result<(), StoreError>;
    pub fn finish_job_and_plan(&mut self, job: JobId, plan: PlanId, outcome: JobOutcome, now_ms: u64)
        -> Result<(), StoreError>;                           // both in one transaction, or neither
    pub fn unfinished_jobs(&self) -> Result<Vec<JobRow>, StoreError>;
    pub fn record_action(&mut self, job: JobId, idx: u32, row: &ActionRow) -> Result<(), StoreError>;
    pub fn replace_recovery_index(&mut self, items: &[RecoveryItemRow]) -> Result<(), StoreError>;  // one transaction
    pub fn recovery_items(&self) -> Result<Vec<RecoveryItemRow>, StoreError>;
    pub fn record_removed_app(&mut self, row: &RemovedAppRow) -> Result<(), StoreError>;
}
```

`PlanState`, `JobState` and `JobOutcome` are the core types of section 3 (`state.rs`), with the stored texts from
`as_str`. The row types are plain structs of core types. Storage does not depend on `recovery`; the engine converts.

**As built:**

- Row types: `JobRow` (`JobRow::started`), `JobKind` (the four plan kinds and `Reconcile`), `ActionRow`,
  `ActionKind`, `ActionOutcome` (`done`, `skipped`, `rolled-back`, `failed`, `cancelled`), `RecoveryItemRow` (its
  `state` is the text of the recovery crate's `EntryState`), `RemovedAppRow`, `PlanStatus`.
- More on `Store`: `plan_status`, `plans_in_state`, `job`, `recent_jobs(limit)` (the history, newest first),
  `action_results`, `removed_apps`, `schema_version`, and `created_now` (true when this `open` found an empty
  database).
- Migration 1 also creates the table `schema_migration`, which records when each migration ran.
- `open` looks before it changes anything: a newer database, one with another `application_id` and one that fails
  `quick_check` are refused and left byte for byte. A missing file is created with mode `0600`; a missing folder is
  `CannotOpen`. The last name of the path is not followed if it is a link.
- `begin_plan` also checks the time. A plan past its time is set to `expired` and reported as
  `PlanNotReady { state: Expired }`. A clock before the plan's creation is `Plan(ClockWentBack)` and leaves it ready.
- `insert_job` takes only a new running job. `set_job_state` refuses `Finished`: `finish_job` sets it with the outcome.
- Plans, action results and removed applications are never overwritten (`Constraint(Duplicate)`).
- `SQLITE_IOERR_SHMSIZE` (4874) is `StoreError::Full`. A start on a disk without a free byte answers it,
  because WAL mode cannot make its `-shm` file. So `EngineError::disk_is_full()` is true for it. On
  Windows the same start answers `SQLITE_IOERR_TRUNCATE` (1546), which is `StoreError::Full` there only
  (13.23).
- SQLite opens its file by path, not by handle. The engine walks the path by handle right before (no link on the
  way, the file is a regular file or missing) and hands over the path of the sandbox root.

## 9. `spidercleaner-platform` and `spidercleaner-engine`

```rust
// platform
pub enum AdapterKind { Fixture, System }
pub fn adapter_kinds() -> &'static [AdapterKind];           // [Fixture] in a debug build
pub trait PlatformAdapter: Send + Sync {
    fn kind(&self) -> AdapterKind;
    fn platform(&self) -> Platform;
    fn root(&self) -> &Arc<FsRoot>;                         // the tree that holds the user's folders
    fn home(&self) -> &RelPath;                             // the home folder inside it (empty for a real root)
    fn inventory(&self) -> Result<Inventory, PlatformError>;
    fn preflight(&self, app: &AppKey) -> Result<Preflight, PlatformError>;
    fn native_uninstall(&self, permit: &MutationPermit, app: &AppRecord, cancel: &CancelToken)
        -> Result<NativeOutcome, PlatformError>;
}
pub enum PlatformError { NotFound, Blocked(BlockReason), NotASandbox, Unsupported, Fs(FsError), BadFixture(String),
    /* for real systems, section 13.3: */ NotImplemented, PermitMismatch, Access(AccessGap), Query(QueryError),
    Command(CommandError), NotPrepared, PreviewChanged }
pub enum Behaviour { Succeeds, Fails { exit_code: i32 }, Cancelled, SaysDoneButStays, NeedsRestart, InventoryIncomplete }
impl FixtureAdapter {                                       // refuses a root whose mode is not Sandbox
    pub fn open(root: Arc<FsRoot>, platform: Platform) -> Result<FixtureAdapter, PlatformError>;
}
pub struct FixtureBuilder { .. }                            // builds a sandbox: apps, leftovers, behaviours
```

The fixture keeps its made-up system in the sandbox: `fixture/` (its own marker `.spidercleaner-fixture`,
`system.json`, `apps/<n>.json` with one `AppRecord` and a `Behaviour` each, `pending/`, `removed/`), `home/` (the
made-up user folders, laid out by the table of section 4 for the chosen platform) and `data/` (empty, for the
engine). The adapter never decides ownership; it only reports.

**As built (platform):**

- A root cannot delete, so "uninstalling" renames the install files into `fixture/removed/` and removes them there
  through a `PrivateDir`, then removes the record file. Leftovers in `home/` are never touched.
- `FixtureAdapter`: `open_dir`, `with_clock`, `inspect`, `restart(permit)` (finishes a `NeedsRestart` uninstall),
  `data_dir`. `FixtureBuilder::build(empty_dir, &permit)` returns a `Fixture` (`root`, `home`, `data_dir`, `adapter`,
  `leftover_path`). `AppSpec` has `slow(ms)` and `not_cancellable()`. `FixtureBuilder::sample` gives about a dozen
  invented applications for the interface and for screenshots.
- A cancel request made before the uninstaller starts is always honoured. A blocked application is refused with
  `Blocked` from the adapter's own record. `preflight` returns blockers, it does not fail.
- A release build lists only `Fixture` too, until a real adapter exists.
- The integration tests run on macOS, Linux and Windows. A few are for Unix only (mode bits, a socket file) and a
  few for Windows only (13.14).

### The engine as built

```rust
pub struct EngineConfig { pub data_dir: RelPath, pub tree_limits: TreeLimits }      // EngineConfig::new(data_dir)
pub struct EnginePorts { pub clock: Arc<dyn Clock>, pub ids: Arc<dyn IdSource>, pub observer: Arc<dyn Observer>,
    pub recovery_failpoints: Arc<dyn Failpoints>, pub failpoints: Arc<dyn EngineFailpoints> }
impl EnginePorts { pub fn system() -> Self; }               // system clock, random IDs, nobody listening, no failpoint
pub trait Observer: Send + Sync { fn progress(&self, progress: &Progress); }
pub struct Progress { pub job: JobId, pub kind: JobKind, pub stage: Stage, pub done: u32, pub total: u32 }
pub enum Stage { Preflight, NativeUninstall, Verify, Quarantine, Restore, Purge }   // the text in job.stage
pub enum EnginePoint { AfterPlanStarted, AfterJobRecorded, AfterNativeUninstall, AfterAction, AfterActionRecorded,
    AfterJobFinished }                                       // the last one: job and plan are both closed
pub trait EngineFailpoints: Send + Sync { fn hit(&self, point: EnginePoint) -> Result<(), InjectedCrash>; }

impl Engine {                                                // Send + Sync, one job at a time
    pub fn open(config: EngineConfig, adapter: Arc<dyn PlatformAdapter>, permit: MutationPermit,
                ports: EnginePorts) -> Result<Engine, EngineError>;
    pub fn startup(&self) -> &StartupReport;                 // what `open` found and did; `read_only` when Busy,
                                                             // `journal_damaged: Some(line)` for a damaged journal
    pub fn reconcile(&self) -> Result<StartupReport, EngineError>;
    pub fn rebuild_journal(&self) -> Result<StartupReport, EngineError>;                 // only when a person asks
    pub fn recovery_items_from_manifests(&self) -> Result<ManifestIndex, EngineError>;   // without the journal
    pub fn inventory(&self) -> Result<Inventory, EngineError>;
    pub fn plan_uninstall(&self, app: &AppKey) -> Result<Plan, EngineError>;              // runs preflight
    pub fn run_uninstall(&self, plan: PlanId, digest: &PlanDigest, cancel: &CancelToken)
        -> Result<UninstallSummary, EngineError>;                                        // holds Option<VerifiedRemoval>
    pub fn scan_leftovers(&self, removal: &VerifiedRemoval) -> Result<LeftoverScan, EngineError>;
    pub fn plan_cleanup(&self, scan: ScanId, chosen: &[CandidateId]) -> Result<Plan, EngineError>;
    pub fn plan_restore(&self, items: &[ItemId]) -> Result<Plan, EngineError>;           // committed, needs-attention
    pub fn plan_purge(&self, items: &[ItemId]) -> Result<Plan, EngineError>;             // committed, as recorded
    pub fn plan_purge_changed(&self, items: &[ItemId]) -> Result<Plan, EngineError>;     // content that differs
    pub fn discard_plan(&self, plan: PlanId) -> Result<(), EngineError>;
    pub fn apply(&self, plan: PlanId, digest: &PlanDigest, cancel: &CancelToken) -> Result<Summary, EngineError>;
    pub fn recovery_items(&self) -> Result<Vec<RecoveryItem>, EngineError>;              // from the journal
    pub fn recovery_index(&self) -> Result<Vec<RecoveryItemRow>, EngineError>;           // from the database
    pub fn history(&self, limit: u32) -> Result<Vec<HistoryEntry>, EngineError>;         // jobs with action results
    pub fn removed_apps(&self) -> Result<Vec<RemovedAppRow>, EngineError>;
}
pub struct UninstallSummary { pub job: JobId, pub plan: PlanId, pub outcome: JobOutcome,
    pub native: Option<NativeOutcome>, pub removal: Option<VerifiedRemoval>, pub reason: Option<Reason> }
pub struct Summary { pub job: JobId, pub plan: PlanId, pub kind: PlanKind, pub outcome: JobOutcome,
    pub actions: Vec<ActionReport>, pub done: u32, pub bytes: u64, pub needs_attention: Vec<ItemId> }
pub struct ActionReport { pub index: u32, pub action: ActionKind, pub item: Option<ItemId>,
    pub path: Option<RelPath>, pub result: ActionOutcome, pub reason: Option<Reason> }
pub enum Reason { Skip(SkipReason), NotRemoved(NotRemoved), Blocked(BlockReason), NeedsAttention,
    ChangedInRecovery }                                      // restored, with content that is not what was moved in
pub const MAX_KEPT_SCANS: usize = 32;
pub enum EngineError { Busy, UnknownPlan, PlanNotReady(PlanState), Plan(PlanError), WrongRoot,
    NotRemoved(NotRemoved), Blocked(BlockReason), UnknownScan, UnknownCandidate, NotSelectable, UnknownItem,
    ItemNotReady(EntryState), NotChanged, BadDataDir, NotASandbox, Lock(io::ErrorKind), Recovery(RecoveryError),
    Store(StoreError), Platform(PlatformError), Fs(FsError), InjectedCrash, Stopped }
```

- **Open.** The data folder is created if it is missing (its parent must exist). It holds `engine.lock`,
  `spidercleaner.db` and `recovery/`. A debug build refuses any adapter that is not the fixture adapter and any root
  that is not a sandbox (`NotASandbox`), once more, on top of the gate of section 2.
- **Uninstall.** `plan_uninstall` runs the preflight and gives no plan for a blocked application. `run_uninstall`:
  preflight again (the version must be the one in the plan), the native uninstall, a fresh inventory with a higher
  generation, `verify_removal`. Without a `VerifiedRemoval` there is no scan and no cleanup plan; this is a type, not
  a check someone must remember. The proof lives in memory only. If the process dies during an uninstall, no cleanup
  is offered for that application afterwards. Outcomes: `completed` when verified, `cancelled`, `partial` for
  "needs a restart" and "list incomplete", `failed` otherwise.
- **Scan.** `scan_leftovers` takes another inventory. An application that is installed again gives
  `NotRemoved(StillInstalled)`. A new application whose identifier equals or starts with the removed one adds
  `OtherOwner`. An incomplete inventory, or an entry of another kind than the table says, makes the candidate unknown.
  Only the places of section 4 are read. Left out completely: the data folder and the recovery folder by identity, a
  place that lies in them, and an entry that holds them. A link, an entry on another volume or one with a mount
  inside is protected. A hard-linked file, a folder that holds one, and a folder over the tree limits are blocked.
- **The engine keeps its scans.** `scan_leftovers` stores each scan in memory (the newest `MAX_KEPT_SCANS`) and
  returns a copy for showing. `plan_cleanup` takes a `ScanId` and reads the engine's own copy: `UnknownScan` for a
  scan this engine did not make or no longer keeps (also after a restart: scan again). A scan that was changed or
  made up outside the engine can therefore not lead to a plan. This matters for the interface step: the web view
  sends IDs, never a scan.
- **Cleanup plan.** `plan_cleanup` accepts only selectable candidates of such a scan, made for this root, and only
  when the removal of that application is on record in the database (`removed_app`). For each candidate it also
  asks `scan::exact_place(app, path)`: the path must be, name for name, the home folder, the folder of a table row
  made for this system and this kind of installation, and the one name that row gives for an identifier that
  qualifies; and that row must be the one the candidate names. `NotSelectable` otherwise.
- **The same check right before each move.** `apply` asks `exact_place` again for every quarantine action, with the
  application and the path of the stored plan, and wants the row's category to be the plan's. An action that fails
  is skipped with `Unsupported` and nothing is moved. `plan_cleanup` makes no such plan. This is the second barrier
  if anything else ever does.
- **Purge plans.** `plan_purge` takes `committed` items and records `PurgeContent::AsRecorded`: when it runs, an
  object that is not exactly what was moved in is skipped. `plan_purge_changed` is the separate, explicit action for
  items that are `needs-attention` and for `committed` items whose content changed. It records what lies in the
  item folder now (`PurgeContent::Changed { found }`), so the confirmation can say that the content differs and show
  it, and the digest covers it. `NotChanged` for a `committed` item that is as it was moved in.
- **Restore plans.** `plan_restore` takes `committed` and `needs-attention` items. A restore whose object has
  changed content is done and reported with `Reason::ChangedInRecovery` (`changed-in-recovery` in the history).
- **Apply.** A cleanup first takes an inventory again. If the application is back, the list is incomplete, or another
  application now has the identifier, every action is skipped. Then one action after the other: the recovery crate
  looks at the object again and compares it with the plan. A restore or purge action whose item is not in the state
  or form the plan recorded is skipped with `Stale` or `Missing`. Outcomes: `completed` when every action was done,
  `cancelled`, `failed` when none was done, `partial` otherwise.
- **Lock.** A job takes `engine.lock` with `File::try_lock`, without waiting, and a mutex inside the process (the
  file lock alone would let a second thread of the same engine in). If another engine holds it the result is
  `EngineError::Busy`. In `open` a busy lock is no error: the engine opens for reading, `startup().read_only` is
  true, and its jobs get `Busy` until the lock is free. Plans can be made without the lock.
- **Each time the lock is taken**, before the job: the recovery folder is opened anew (its journal is read from the
  disk, so two engines that take turns never work on an old copy), reconciled, orphan item folders with a whole
  manifest and object are adopted, jobs that are not finished and plans that are `executing` are closed as
  `interrupted` (the lock is held, so they belong to a process that died), ready plans past their time are set to
  `expired`, and the index is compared with the journal and rewritten if it differs. A `reconcile` job is written to
  the history when anything had to be put right.
- **Plans.** A plan exists in the database only, starts once, with its digest, before its time. An expired plan
  always gives `Plan(Expired)`, a used or discarded one `PlanNotReady`. A refused start does not use a plan up.
- **Cancelling.** The token is read between actions and handed to the adapter. It is never read between steps 2 and 7
  of a quarantine, nor inside a restore or purge of one item. Remaining actions are recorded as `cancelled`.
- **A damaged journal.** `open` does not fail on `JournalCorrupt`. The engine opens, `startup().journal_damaged`
  names the line, and nothing is looked at or changed. The list of applications, the history, the index in the
  database and `recovery_items_from_manifests` work. `recovery_items`, `reconcile` and every job return
  `Recovery(JournalCorrupt)`, also an uninstall, because a job reconciles first. `rebuild_journal` is the explicit
  way out, for when a person has asked: under the lock it sets the damaged journal aside (section 7), starts a new
  one, adopts every item folder whose manifest and object are whole, lists the rest in `orphans`, and reports the
  new name of the damaged file in `journal_rebuilt`.
- **A job and its plan are closed in one transaction** (`finish_job_and_plan`). After a crash both are open (the
  job is found and both are closed as `interrupted`) or both are closed with the job's outcome. The history never
  says that a job completed while its plan counts as interrupted.
- **Order of writes for one action:** journal first (recovery), then `action_result`. The index of recovery items is
  written once at the end of a job, not after each action. A crash in between is put right the next time the lock is
  taken.
- **Errors in a job.** An error that stops a job closes it as `failed`, as far as that is possible. A played crash
  (`InjectedCrash`) closes nothing, and the engine then answers `Stopped` to everything that changes something.
- The native confirmation of the user belongs to the interface step (section 12.6). Until then `apply` is called
  by tests only.

## 10. Tests each crate must have

All tests create their own sandbox with `tempfile` and `FsRoot::create_sandbox` (with a sandbox permit). They run
on the Linux VM. The fsops and recovery tests that depend on the file system also run on macOS, inside the temp
folder only.

- **core:** `RelPath` refusals; plan golden bytes and digest; every `seal` and `check_start` refusal; expiry at the
  exact millisecond; the place table has no duplicate; `match_name` and `other_owner` cases (exact, case only,
  extended, prefix, equal); `verify_removal` for every `NativeOutcome`; only cache is ever preselected; no permit
  without the gate (`real_roots_permit` fails for a debug build and for every wrong identifier).
- **fsops:** path through a link refused at every position; link swapped in after `stat` (the test swaps between the
  two calls through a hook compiled only in tests) ends with the original back and `IdentityChanged`; destination
  that appears before the rename gives `AlreadyExists` and loses nothing; case-only collision on macOS; another volume
  gives `CrossVolume` (this needs one folder that spans volumes, which a test cannot make without special rights:
  the run on the Linux VM starts its container with two `--tmpfs` mounts and names the folder in
  `SPIDERCLEANER_TEST_SPLIT_ROOT`; without the variable the test prints that it did not run); hard links counted; tree limits; marker missing gives `NotASandbox`;
  wrong permit refused, also by `create_sandbox`; `remove_tree` cannot be reached outside a `PrivateDir`;
  `remove_file` and `remove_empty_dir` take one regular file and one empty folder and nothing else; no absolute
  path enters any function.
- **recovery:** the full round trip for a file and a folder with links inside; every skip reason; rollback when a file
  is added between validation and move; restore onto an existing destination and with a missing or linked parent;
  purge; journal with a torn last line, a bad middle line and a gap. A purge of a swapped or changed object is
  skipped, and so is one whose plan describes something else than what is there. Changed content is restored and
  reported; another object in the item folder is not. A foreign object that a doubly raced rename left in the item
  folder is kept and the entry needs attention (fsops hooks `BeforeRename` and `BeforeRenameBack`). An item folder
  with something else in it is never removed. A damaged journal is set aside under a new name and the items come
  back from their manifests. **Fault injection:** for every `FailPoint`, run
  the operation with a crash there, open again, reconcile, and assert: the object is in exactly one place with its
  identity and tree digest unchanged, the entry is in the state the table names, a second reconcile changes nothing.
  One more test kills a child process for real (`std::process::abort` at a named point, the test binary starting
  itself) and checks the same. Every row of the reconciliation table has a test.
- **storage:** migration from empty; a newer version refused; `begin_plan` succeeds once and only from `ready`, also
  from two connections; a stored plan with changed bytes fails `from_stored`; index replaced in one transaction.
- **platform:** each `Behaviour`; the fixture refuses a root that is not a sandbox; `compile_fail` for the real module.
- **engine** (`crates/engine/tests/e2e`, with the fixture adapter, the real database and the real recovery folder):
  the whole flow on both place tables; no cleanup after a failed, cancelled or pretended uninstall, also with a proof
  made by hand; names that only look alike, an installed identifier that starts with the removed one, links, hard
  links and wrong kinds are never actionable; only caches are preselected; expired, reused, discarded, wrong-kind
  and wrong-digest plans; changed objects skipped; restore gives back the same content, rights, times and inode
  numbers; restore onto something that exists, with a missing parent and through a link; purge, also of a read-only
  folder; cancel between actions and while the uninstaller runs; a played crash at every point of a quarantine, a
  restore and a purge, and between the engine's own writes, each followed by a new start; a child process that is
  really killed in a cleanup; a second engine and a second process get `Busy`; database deleted, and database and
  journal deleted, then rebuilt; the data folder never shows up as a candidate, wherever it is put. A changed
  copy of a scan leads to the plan of the real scan and an unknown scan to none; one flipped bit in the journal
  leaves an engine that opens, lists the items from the manifests, refuses every job and rebuilds when asked; the
  two kinds of purge; a restore of changed content. Unit tests inside the engine put a wrong path into the kept
  scan and into a stored plan and see both checks of `exact_place` stop it.
  Not covered at this level: `AfterRollbackRename` (the recovery crate's own tests cover it) and a move across
  volumes (covered in fsops and recovery with `SPIDERCLEANER_TEST_SPLIT_ROOT`).

Windows: the crates are checked with clippy and their tests are run on a Windows machine with the MSVC tools. The
tests of fsops, recovery, platform and the engine run there for real since the move and the purge exist (13.14
has the numbers and what differs).

## 11. Not in this design

The logic and the bindings of the real adapters (section 13 is their design); moves
across volumes; application bundles in quarantine;
places outside the user's folders; rules for single apps; a retention time for the recovery folder; compaction of the
journal; protection against another program of the same user that edits the journal or the database on purpose.

Known limits of what is built:

- After a crash during an uninstall the proof of removal is lost, so no leftover scan is offered for that application.
- An item folder that holds another object than the one that was moved in (`needs-attention`) cannot be restored
  by the app. It can be purged as changed content, or the user takes the object out by hand.
- An object in an item folder that is over the tree limits cannot be fingerprinted, so `plan_purge_changed` refuses
  it. It stays until the user removes it by hand.
- After `rebuild_journal`, an item folder that holds only a manifest, or whose object is not what the manifest
  says, stays listed as an orphan. Nothing removes it. An item whose object is the one of the manifest but has
  changed content can not be restored through the app in that state, because the new journal does not know it.
- A scan lives in the memory of the engine that made it. After a restart the user scans again.
- An object whose top folder its owner may not write cannot be moved (the system refuses the rename). It is skipped.
- On macOS a file with the "locked" flag inside a quarantined folder keeps that folder from being purged.
- The tree digest does not cover where a link points. Identity is the volume of the recovery folder and the
  file number (section 7, "As built"): a number that the system gives out again after a delete could pass as
  the same object.
- After a restore from a backup, or a home folder copied to another disk, every file number is new. The items
  then show as changed: a restore is refused (`Stale`) and only a purge of changed content works.
- A crash while the recovery folder's marker is first written is repaired by the next start when the marker
  is cut off or empty (section 7). A marker filled with zero bytes still leaves a folder that must be removed
  by hand.
- The index of recovery items is one job behind while a job runs.
- The leftover scan does not say which places it could not read.

## 12. The app layer

> **Status:** built on both sides. Every command has a handler and every screen exists, with the tests named in
> 12.14 and 12.15. A development run on macOS was walked through by hand on 2026-12-24: list, uninstall with the
> native dialog, verified removal, the outcomes that are no removal, leftovers, move to the recovery folder,
> restore, delete for good, changed content, history, settings, About, reset of the sample data. Not seen: Linux
> and Windows windows, a released build, and an update. Where the code differs from the text below, "As built" at
> the end of 12.15 says so.

The app layer is the Tauri crate `desktop/src-tauri` and the web UI `desktop/src`. It runs the engine and shows
it. It adds no rule of its own about what may be removed: the engine and the core decide that.

Two people can build it at the same time. One writes Rust in `desktop/src-tauri`, one writes React in
`desktop/src`. What they share is the contract in 12.14. Neither changes it alone.

### 12.1 Parts

| Module (`desktop/src-tauri/src`) | Holds |
| --- | --- |
| `dto.rs` | Every JSON shape and the error type. Written. |
| `commands.rs`, `commands/*.rs` | One function per command. Thin: arguments in, a call on `AppCore`, a view out. |
| `core_state.rs` | `AppCore`, the one managed state: the gate, the mode, the engine, the plans that wait, the proofs of removal, the job slot, the last report. |
| `sample.rs` | Where the test folder is, building it, opening it, resetting it. The only code that deletes by path (12.3). |
| `consent.rs` | `Prompt`, the functions that make one from a plan, the trait `Consent` and its native implementation. |
| `views.rs` | Engine and core values to `dto` views. Display paths and sizes as text. |
| `observer.rs` | The engine's `Observer`: updates the job slot and sends `job-progress`. |
| `settings.rs` | `settings.json` and `state.json`. |
| `about.rs`, `links.rs` | About data, the bundled texts, the addresses of the links. |
| `updater.rs` | The state machine of 12.10 around the Tauri updater plugin. |
| `menu.rs` | The Mac menu, with "About SpiderCleaner" and "Settings" once the screens exist. |

The crate depends on `spidercleaner-core`, `spidercleaner-engine` and `spidercleaner-platform`. It needs the
platform crate to build and open the fixture and for its error type. It does not use `fsops`, `recovery` or
`storage` directly.

New crates, newest stable on 2026-12-24 (crates.io): `tauri-plugin-opener` 2.7.3 to open a link in the browser,
and for the native dialogs `rfd` 0.18.0 on macOS and Windows and `gtk` 0.19.0 on Linux. Both dialog crates are
already part of Tauri's own tree, in these versions. All are called from Rust only. The window gets no plugin
permission and the web UI gets no plugin package (a test checks that). There is no dialog plugin: 12.6 says why.

**One addition to the engine.** `Engine::plan(&self, id: PlanId) -> Result<Option<(Plan, PlanState)>, EngineError>`,
a read-only pass to `Store::load_plan`. The history needs it to name the application of a job. It comes with a
test. Nothing else in the six crates changes.

**Threads.** The engine blocks. Every command that touches it is an `async` command that does the work in
`tauri::async_runtime::spawn_blocking`. A native dialog is opened with `blocking_show` from such a thread, never
from the main thread.

### 12.2 What a build shows

`AppCore` decides the mode once, at start, from `BuildSafety::current(identifier)`:

| Build | Mode | What the window shows |
| --- | --- | --- |
| Identifier ends in `.dev` (every debug build, see `must_not_start`) | `sample` | Made-up applications from the fixture adapter in a test folder. A banner says so on every screen. |
| Released identifier, release build | `system` (13.4) | The applications of this computer, from the adapter of its system. No sample banner. If the home folder or the data folder below it cannot be opened: `unavailable`, reason `open-failed`. If the cause is a full disk: reason `disk-full` (13.13). |
| Any other identifier that is not a development one | `unavailable`, reason `no-adapter` | "Not available in this build" on Applications, Leftovers, Recovery and History. Settings and About work. |
| `.dev` identifier on a system the app has no made-up applications for | `unavailable`, reason `sample-unsupported` | The same state with its own sentence. macOS, Linux and Windows all have a test folder (`core_state::CAN_SANDBOX`), so no build the project makes shows this. |
| `.dev` identifier, test folder cannot be opened | `unavailable`, reason `sample-damaged` | The state, and "Reset sample data". |
| Either mode, the disk is full when the data is opened | `unavailable`, reason `disk-full` | "The disk is full", with what to do: free some space, quit, open again. No reset is offered, also in a development build. |

A release build never creates a test folder and never shows a sample application. The mode `system` is decided
only by `may_act_on_real_roots()`, and its code is in `system_mode.rs`, which a debug build does not contain.

In `unavailable` every list, plan and run command rejects with `unavailable`. The window does not call them: it
reads `app_state` first.

The text for `no-adapter`: "This build of SpiderCleaner may not list or uninstall applications. It reads and
changes nothing on this computer."

The banner in `sample`: "Sample data. These applications are made up and live in a test folder. Nothing on this
computer is changed." It has an icon and cannot be closed.

The sample applications have invented names and publishers (see `crates/platform/src/fixture/sample.rs`). None
is a real product. Their identifiers lie under the reserved example domain (`com.example.lumavane.notes`), so
none can be the identifier of a real application, and a test checks that. The banner says the rest.

### 12.3 The test folder of a development run

```text
<app data folder>/            app.path().app_data_dir(): ends in io.spidercleaner.desktop.dev
  state.json                  12.9
  sandbox/                    the root of the made-up system (FsRoot, mode Sandbox)
    .spidercleaner-sandbox
    fixture/                  the fixture's own records
    home/                     the made-up user's folders. `~` in every display path
    data/                     the engine's data folder: engine.lock, spidercleaner.db, recovery/
```

The app data folder is `~/Library/Application Support/io.spidercleaner.desktop.dev` on macOS and
`~/.local/share/io.spidercleaner.desktop.dev` on Linux. `settings.json` is in `app_config_dir()`, which is the
same folder on macOS and `~/.config/io.spidercleaner.desktop.dev` on Linux.

**At start**, in mode `sample`:

1. Refuse unless `safety.dev_identifier()` is true and the last name of the app data folder is the identifier.
2. Remove what an earlier reset left (`sandbox.old-<digits>`), with the checks of "Reset" below.
3. `sandbox/` missing: create it empty and call `FixtureBuilder::sample(Platform::current()).build(dir, &permit)`.
4. Open: `FixtureAdapter::open_dir(dir, platform)`, then `Engine::open(EngineConfig::new(adapter.data_dir()),
   adapter, safety.sandbox_permit(), ports)`. `ports` is `EnginePorts::system()` with the observer of 12.5.
5. `FsError::Unsupported` gives `sample-unsupported`. Any other failure gives `sample-damaged`. A crash between
   steps 3 and 4 leaves half a fixture, which ends here too.

The permit is always `sandbox_permit()`. The app layer never asks for `real_roots_permit()` in this step.
`AppCore` keeps the `Arc<FixtureAdapter>` next to the engine: it needs `root()` and `home()` for display paths
and `restart()` for `sample_play_restart`.

**Reset sample data** (`reset_sample_data`, Settings, and the `sample-damaged` state):

1. `sample-only` unless the mode decision said sample. `job-running` while a job runs or a confirmation is open.
   `busy` while the engine is read-only.
2. Native dialog (12.6). No: `{"status":"declined"}`.
3. Drop the engine, the adapter, the waiting plans and the proofs of removal. This closes the database and the lock.
4. Rename `sandbox` to `sandbox.old-<unix ms>` in the same folder.
5. Build and open a fresh one as at start.
6. Remove the old folder. Send `app-state`. Answer with the new state.

This is the only place in the app that deletes by path (`std::fs::remove_dir_all`). It removes a folder only
when all of this holds: the mode is sample; the folder is a direct child of the app data folder; its name is
`sandbox.old-` and digits; it is a real folder, not a link (`symlink_metadata`); it holds the marker file
`.spidercleaner-sandbox` with the first line `spidercleaner-sandbox v1`. A `sandbox` folder without the marker
is renamed to `sandbox.unknown-<unix ms>` and never deleted. A folder that cannot be removed stays and is tried
again at the next start. Each check has a test, and one test shows that a link named `sandbox.old-1` is left
alone with what it points to.

**Play a restart** (`sample_play_restart`): `FixtureAdapter::restart(&permit)`. It finishes the uninstall of a
sample application that said "needs a restart". The same refusals as step 1 above, no dialog: the person
confirmed that uninstall already, and only the test folder changes. The engine made no proof of removal for it,
so no leftover scan is offered afterwards. That is the known limit of section 11, shown as it is.

### 12.4 Commands

All names are in `desktop/contract/commands.json`, in this order. Arguments are named as in the table. A command
returns `Result<View, IpcError>`. "Dialog" means: Rust opens a native confirmation before it changes anything.

| Command | Arguments | Result | Errors (besides `unavailable`, `storage`, `internal`) | Dialog |
| --- | --- | --- | --- | --- |
| `app_state` | | `AppStateView` | none. Never `unavailable`: it says so in the view | |
| `refresh_state` | | `AppStateView` | `job-running` | |
| `list_apps` | | `AppsView` | | |
| `list_removals` | | `RemovalsView` | | |
| `list_recovery` | | `RecoveryView` | | |
| `list_history` | `limit: u32` (1 to 500) | `HistoryView` | `bad-argument` | |
| `app_detail` | `app: AppKey` | `AppDetailView` | `unknown-app`, `system-failed` | |
| `app_icon` | `app: AppKey` | the bytes of a PNG or an SVG file, not JSON (at most 262144; an SVG at most 131072). Empty: no icon, also while another read of the same icon runs | none. Never `unavailable`: no engine, an unknown application and a failed read are all "no icon" | |
| `app_size` | `app: AppKey` | `{ bytes: number \| null, complete: boolean }`. `bytes: null`: not known, also while another call measures the same application. `complete: false`: "more than". Kept in memory (at most 4096) until the list is read anew with the application in it | none. Never `unavailable`: no engine, an unknown application and a failed read are all "not known" | |
| `app_data` | `app: AppKey` | `{ state: 'measured' \| 'unsupported' \| 'busy' \| 'gone', places: [{ displayPath, bytes \| null, entries \| null }], totalBytes, complete }`. `busy`: a job runs, a confirmation is open, or the same application is being measured. `gone`: not listed any more, or it could not be looked at. Never kept | none. Takes no job slot, makes no scan and no plan | |
| `plan_uninstall` | `app: AppKey`, `options: { removeSystemSettings }` (may be left out) | `PlanView` | `job-running`, `unknown-app`, `blocked`, `system-failed` | |
| `scan_leftovers` | `removal: JobId` | `ScanView` | `job-running`, `removal-not-on-hand`, `not-removed` | |
| `plan_cleanup` | `scan: ScanId`, `candidates: Vec<CandidateId>` | `PlanView` | `job-running`, `nothing-selected`, `unknown-scan`, `unknown-candidate`, `not-selectable`, `plan-invalid`, `wrong-root` | |
| `plan_restore` | `items: Vec<ItemId>` | `PlanView` | `job-running`, `nothing-selected`, `unknown-item`, `item-not-ready`, `journal-damaged`, `plan-invalid` | |
| `plan_purge` | `items: Vec<ItemId>` (at most 12) | `PlanView` | the same, and `too-many-items` | |
| `plan_purge_changed` | `items: Vec<ItemId>` | `PlanView` | the same, and `not-changed` | |
| `discard_plan` | `plan: PlanId` | `null` | none: an unknown plan is no error | |
| `run_plan` | `plan: PlanId` | `RunOutcomeView` | `job-running`, `unknown-plan`, `plan-expired`, `plan-not-ready`, `busy`, `journal-damaged`, `blocked`, `wrong-root`, and on a real system `permission-needed`, `preview-changed`, `not-prepared`, `system-failed` | yes |
| `cancel_job` | | `bool` | none | |
| `rebuild_journal` | | `ConfirmedStateView` | `job-running`, `busy` | yes |
| `reset_sample_data` | | `ConfirmedStateView` | `sample-only`, `job-running`, `busy` | yes |
| `sample_play_restart` | | `u32` | `sample-only`, `job-running`, `busy` | |
| `get_settings` | | `Settings` | none | |
| `set_settings` | `change: SettingsChange` | `Settings` | `bad-argument` | |
| `about_info` | | `AboutInfo` | none | |
| `about_document` | `document: DocumentId` | `AboutDocument` | `document-unavailable` | |
| `open_link` | `link: LinkId` | `null` | `link-unavailable` | |
| `open_settings` | `gap: AccessGapId` | `null` | `link-unavailable` (not macOS) | |
| `update_state` | | `UpdateStateView` | none | |
| `update_check` | | `UpdateStateView` | `update-unavailable` | |
| `update_download` | | `UpdateStateView` | `update-unavailable`, `update-not-ready` | |
| `update_restart` | | `null` | `update-unavailable`, `update-not-ready`, `job-running` | |

What each one does:

- **`app_state`** reads what `AppCore` holds. **`refresh_state`** calls `Engine::reconcile()`: it takes the lock
  and brings unfinished work to a known state, as every job does first. `Busy` is no error here: the view says
  `readOnly: true`. `JournalCorrupt` is no error either: the view says `journalDamaged`. It is the "Check again"
  button.
- **`list_apps`** is `Engine::inventory()` with `sample: true` in sample mode. The entries are the core's
  `AppRecord`s unchanged. The list itself carries no size and no icon. Both are asked for afterwards, one
  application at a time: `app_icon` (13.27), `app_size` and `app_data` (13.28).
- **`list_removals`** is `Engine::removed_apps()`, newest first. `canScan` is true only for a job whose
  `VerifiedRemoval` this process still holds.
- **`list_recovery`** is `Engine::recovery_items()` without the entries that have ended. When the journal is
  damaged it is `Engine::recovery_items_from_manifests()` with `source: "manifests"`. `orphans` come from the
  last `StartupReport`. `appName` comes from `removed_apps`.
- **`list_history`** is `Engine::history(limit)`. The application of a job comes from its plan (`Engine::plan`)
  and its name from `removed_apps` or the current list, else `null`.
- **`plan_*`** call the engine function of the same name, keep the returned `Plan` in `AppCore` and return a
  view of it. At most 8 plans wait. The oldest is discarded (also in the engine) when a ninth comes. An empty
  list of IDs is `nothing-selected` before the engine is asked.
- **`scan_leftovers`** looks up the `VerifiedRemoval` that `AppCore` kept for that uninstall job and calls
  `Engine::scan_leftovers`. Each call is a fresh scan. `removal-not-on-hand` after a restart of the app.
- **`run_plan`** is 12.6. **`cancel_job`** sets the `CancelToken` of the running job. It returns false when no
  job runs. The engine reads the token between two actions and before the uninstaller starts.
- **`discard_plan`** forgets a waiting plan and calls `Engine::discard_plan`. The window calls it when
  `run_plan` was refused: such a plan is not run from the window again, and a start that met a held lock had
  kept it waiting.
- **`plan_purge` and `plan_purge_changed`** take at most 12 items (`consent::MAX_LISTED`) and reject a longer
  list with `too-many-items`, whose detail is that number. The window lets the person choose no more for a
  delete (`MAX_PURGE_ITEMS` in `ipc.ts`; a test holds the two numbers together). Why: 12.6.
- The commands `app_info` and `build_safety` of step 1 are gone. No screen used them, and the window is
  granted only what it calls.

**Errors.** `IpcError` is `{ code, message, detail }`. The window decides from `code` and shows its own text for
it. `message` is English for a log. `detail` is a value of a list: the plan state for `plan-not-ready`, the
reason for `blocked` and `not-removed`, the item state for `item-not-ready`, the line for `journal-damaged`.
`From<EngineError> for IpcError` is written in `dto.rs` and tested. Errors that the app layer makes itself:
`unavailable`, `job-running`, `removal-not-on-hand`, `nothing-selected`, `bad-argument`, `sample-only`, the
update, link and document codes. `storage` covers the database, the file system and the lock. The window shows
"SpiderCleaner could not read or write its own data." for it and offers "Try again".

### 12.5 Events

Rust sends four events to the window `main` (`emit_to`). The window sends none. The capability grants
`core:event:allow-listen` and `core:event:allow-unlisten` and nothing else of Tauri's own.

| Event | Payload | Sent when |
| --- | --- | --- |
| `app-state` | `AppStateView` | The state changes: a job starts or ends, a cancel is asked, the lock or the journal state changes, the sample data is reset. |
| `job-progress` | `JobProgressView` | The engine's observer is called: between two actions and at each stage. |
| `update-state` | `UpdateStateView` | The updater changes state. While downloading at most four times a second. |
| `navigate` | `NavigateView` | A menu item was chosen: "About SpiderCleaner" (`about`) or "Settings" (`settings`). |

`app-state` is read and sent under one lock (`AppCore::announce`), so the window gets the states in the order
they were true. Two threads can send it at the same moment, for example a cancel that meets the end of its job.
Without the lock the older state could arrive last and leave a job on the screen for good.

An event is not repeated. After it starts listening, the window reads `app_state` and `update_state` once. It
does the same after a reload.

**A page that was loaded again.** The answer of `run_plan` goes only to the page that started it. A page that
was loaded again while the dialog was open or the job ran has no runner waiting. So `core.ts` notices a job
that ends without a runner of this page having claimed its plan (`core.claim`), reads the newest 20 history
entries and shows a notice: "A job ended that this window did not follow from its start.", the kind, the
outcome, "Show in History" and "Dismiss". When the history does not name the job or cannot be read, it says
"How it ended is in History." and makes up no outcome. The page also takes F5 (with any modifier) and Cmd or
Ctrl with Shift and R away from the web view, and the web view's own menu (which offers Reload) opens only
in a text field and on the selected text itself. Text that is selected in another place, or in the search
field, opens no menu elsewhere. Tested in `tests/guards.test.tsx`. A released Windows build also refuses
every load after the first in Rust (`may_navigate_on` in `lib.rs`), so "Refresh" does nothing there. What was
seen in real windows, and what was not: 13.21.

The observer runs on the job's thread. It updates the job slot (`job`, `stage`, `done`, `total`) and sends
`job-progress`. It does not send `app-state` for each step.

### 12.6 Consent

**Rule.** A step that changes something outside the app's own settings runs only after a native dialog that
Rust opened, and that dialog shows what Rust holds, not what the window sent. The window passes a plan ID. It
never passes a digest, a path or a text for the dialog. There is no command that runs a plan without the dialog
and no setting that turns the dialog off.

```rust
// consent.rs
pub struct Prompt { pub title: String, pub body: String, pub confirm: String, pub cancel: String, pub warning: bool }
pub trait Consent: Send + Sync { fn ask(&self, prompt: &Prompt) -> bool; fn tell(&self, message: &str); }
pub struct NativeConsent { /* app handle */ }          // the system's own dialog, parent = the main window
pub(crate) enum Ending { Pressed(String), NoButton }   // how a dialog ended, as the system reported it
pub(crate) fn is_yes(ending: &Ending, confirm: &str) -> bool;         // only Pressed(confirm)
pub fn prompt_for_plan(plan: &Plan, ctx: &PromptContext) -> Prompt;   // pure, tested
pub fn prompt_for_rebuild(line: u64, ctx: &PromptContext) -> Prompt;
pub fn prompt_for_reset(sandbox: &Path) -> Prompt;
```

`AppCore` holds an `Arc<dyn Consent>`. The app always puts `NativeConsent` there. A fake that answers by itself
exists only under `#[cfg(test)]`. `PromptContext` is what Rust knows besides the plan: the name of the
application from its own inventory, where each item of the recovery folder came from and whose it is, the
display-path function, and whether this is sample data.

**No plugin between the app and the dialog.** The app opens the system's dialog itself: `rfd` on macOS and
Windows, a GTK dialog of its own on Linux (`consent/gtk_dialog.rs`). `tauri-plugin-dialog` was used first and
taken out, for two reasons that were both shown by a test:

- The plugin turned "the dialog ended without a button" into the label of the second button. With Cancel as
  the first button (the order macOS needs, see below) that made every such ending a yes. Now an ending is
  either `Pressed(label)` or `NoButton`, and only `Pressed` with the label of the confirming button is a yes
  (`is_yes`). The order of the buttons decides which key presses which button and nothing else.
- The message box the plugin opens on Linux names no default button, so GTK gives the focus to the first one
  and Return, keypad Enter and the space bar press it. The app's own GTK dialog gives each button its own
  response, names its default and gives it the focus. For a `warning` prompt the default is Cancel.

**`run_plan(plan)`, step by step:**

1. Find the waiting plan by its ID in `AppCore`. Not there: `unknown-plan`.
2. Take the job slot as "confirming". Taken: `job-running`. From here every other plan, run, reset and update
   restart is refused until the slot is free. The state still says `job: null`: a dialog is not a job, and
   nothing is announced for it.
3. The journal is damaged: `journal-damaged`. Past its time: `plan-expired`. A purge plan with more than 12
   actions: `too-many-items`. In each case the plan is forgotten and nobody is asked.
4. Make the `Prompt` from the plan's body and ask. The dialog blocks its thread, not the window's.
5. No: `Engine::discard_plan`, free the slot, answer `{"status":"declined","plan":..}`.
6. Yes: fill the slot (`RunningJobView`), send `app-state`. Call `Engine::run_uninstall(id, digest, &cancel)` for
   an uninstall plan and `Engine::apply(id, digest, &cancel)` for the others, with the digest of Rust's own copy.
   The engine checks the time again. A plan that ran out while the dialog was open ends as `plan-expired` and
   nothing was done.
7. Keep a `VerifiedRemoval`, if the uninstall gave one, under the job's ID. Write into the report which items
   need a person now (12.8). Free the slot, send `app-state`, answer `{"status":"finished","result":..}`.

A job that fails as a whole (`EngineError`) rejects the call with its code. A job that ran and did not do
everything is no error: it is a result with `outcome` and a reason per action.

**The dialogs.** Each has two buttons. The first line of the body, in sample mode only: "Sample data. `~` is the
test folder <sandbox>/home. Nothing else on this computer is changed." The last line of a plan dialog:
"Plan <first 8 digits of the digest>". The window shows the same 8 digits while it waits, so the person can see
that both mean one plan. Paths are display paths. Sizes are decimal units with one digit.

**A dialog accounts for every action.** A plan that deletes for good has at most 12 actions (`MAX_LISTED`), and
its dialog names each one: `plan_purge`, `plan_purge_changed` and `run_plan` refuse a longer one, and the prompt
function for a purge leaves nothing out whatever it is given. A plan that can be undone (cleanup, restore) may
be longer. Its dialog names the first 12 and then counts the rest from Rust's own data, by category for a
cleanup and by application and category for a restore:

```text
and 3 more:
  Lumavane Notes, Caches: 2
  Brightmere Calendar, Settings: 1
```

| Opened by | Title | Body, from Rust's own data | Buttons |
| --- | --- | --- | --- |
| `run_plan`, uninstall | Uninstall <name>? | Name, version, identifier, source, scope. "SpiderCleaner starts the system's own uninstaller. An uninstall cannot be undone from here. Then it checks that the application is gone. Leftovers are not touched in this step." | Uninstall / Cancel |
| `run_plan`, cleanup | Move N leftovers of <name> to the recovery folder? | Count and size per category. The paths. If any is settings or data: "This includes settings or data of the application." Then: "Nothing is deleted. You can put each one back from Recovery." | Move to recovery folder / Cancel |
| `run_plan`, restore | Put N items back? | The paths. "Each one goes back to where it was. Nothing is replaced: an item whose place is taken stays in the recovery folder." | Restore / Cancel |
| `run_plan`, purge, all `as-recorded` | Delete N items for good? | The paths and the total size. "This cannot be undone." | Delete for good / Cancel |
| `run_plan`, purge with `changed` content | Delete N changed items for good? | Per item: the path, what was moved in (kind, size, entries) and what is there now, or "nothing is there now". "The content is not what SpiderCleaner moved in. It is deleted as it is now. This cannot be undone." | Delete changed content / Cancel |
| `rebuild_journal` | Start a new recovery journal? | "The journal of the recovery folder is damaged at line N. SpiderCleaner keeps the damaged file under a new name and starts a new journal. Items that are whole are taken into it. What only the old journal knew is lost: which items needed attention, and the record of what was restored or deleted." | Start a new journal / Cancel |
| `reset_sample_data` | Reset the sample data? | "The made-up applications, the recovery folder and the history of this development build are replaced by a fresh set. Folder: <sandbox>. Nothing else on this computer is changed." | Reset sample data / Cancel |

**What counts as a yes, and which key presses what.** Only a press of the confirming button is a yes. Escape,
the close button, a dialog the system took away and a dialog that could not be opened are a no. For a step that
cannot be undone (`Prompt::warning`: uninstall, both purges, the new journal, the reset) the Return key must not
confirm:

| System | How | Checked |
| --- | --- | --- |
| macOS | Cancel is the first button. An alert's first button is the one Return presses, and a button named "Cancel" takes Escape. | Seen in a development run, 2026-12-24. |
| Linux | Cancel is the default response and has the focus. | Run under a test display with the keys sent by `xdotool`, 2026-12-24: Return, keypad Enter, the space bar, Escape and the window's close all gave no. Tab and then Return, which moves the focus to the other button first, gave yes. |
| Windows | Cancel is the first button, which a task dialog makes its default. | Typed in the window of a release build on the test machine, 2026-12-25 (13.20), with the dialog in front and the focus on Cancel: Return and Escape on the uninstall dialog, Return, the space bar and Escape on the delete dialog all gave no, and nothing was changed. Tab and then Return gave yes. Return on the move dialog, which can be undone, gave yes. |

A step that can be undone (move, restore) keeps its confirming button as the default.

One confirmation per step. The window shows no second "Are you sure?" of its own. A screen calls `plan_*` and
then `run_plan` straight away. While the dialog is open it shows "Answer the question in the dialog" with the
summary of the `PlanView` and the 8 digits.

Restore is in the list of confirmed steps although it deletes nothing: it changes the user's folders.

### 12.7 One job, one window, one lock

- **One job in the app.** The job slot of `AppCore` is free, confirming, running, or held for a restart (12.10).
  Everything that would change something asks for it first and gets `job-running` otherwise. Reading commands
  never wait for it.
- **Cancel.** `cancel_job` sets the token and `cancelRequested`. The engine stops between two actions. It never
  stops inside one move. An uninstaller that has started may not stop: the screen says so.
- **Close and quit.** While a job runs or a confirmation is open (`AppCore::must_stay_open`), a close request
  of the window and an exit request of the app are refused, and a native message says: "A job is still running.
  Wait for it or cancel it first." The app does not cancel by itself. The app's own Quit item asks the same
  question first.
- **What this does not cover.** On macOS a quit from the Dock, a logout and a shutdown end the app without
  asking it: the window library (tao 0.38) has no handler for `applicationShouldTerminate`, so no exit request
  reaches the app and nothing can be refused. The same holds for a kill and a power cut on every system. Then
  the engine's reconciliation puts things right at the next start (section 9). Adding that handler needs
  `unsafe` code, which the workspace forbids. It is not planned.
- **One instance.** The single-instance plugin stays as it is: a second start raises the first window. It is
  keyed on the identifier, so a development run and an installed app do not meet.
- **The lock of the data folder.** `engine.lock` is held only while a job runs. Another process can hold it (a
  later command-line tool, a second copy started in another way). Then `Engine::open` gives `read_only`, and the
  view says `readOnly: true`. The window shows on every screen: "Another SpiderCleaner process is working on the
  data folder. This window only reads." with "Check again" (`refresh_state`). Every button that plans or runs is
  disabled with that reason. Lists still load. A job that meets a held lock later rejects with `busy`, and the
  view turns to `readOnly: true` until a refresh or a job gets the lock.
- **After a job**, the window reads again what the job may have changed: the lists of the screen it is on.

### 12.8 Damaged journal, changed content, needs attention

- **`journal_damaged`.** `AppStateView.engine.journalDamaged` is the line. Applications and History work.
  Every plan and run rejects with `journal-damaged`, so their buttons are disabled with the reason. Recovery
  shows the list from the manifests (`source: "manifests"`), read-only, and the names in `unreadable`. A banner
  with an icon says: "The journal of the recovery folder is damaged at line N. Nothing can be uninstalled,
  moved, restored or deleted until a new journal is started."
- **`rebuild_journal`.** The button "Start a new journal..." on that banner. Native dialog, then
  `Engine::rebuild_journal()`. The answer carries the new state. Its `report.journalRebuilt.keptAs` is the name
  of the kept file, `report.adopted` the items taken in and `report.orphans` the folders left alone. Recovery
  shows these three as a notice until the screen is left.
- **A purge that meets changed content.** `plan_purge` records "as it was moved in". When it runs, an item
  whose content differs is skipped with the reason `stale`. The result lists it with: "Not deleted. The content
  is not what was moved in." and the button "Review changed content...".
- **`plan_purge_changed`.** That button, and "Delete changed content..." on an item that needs attention. The
  `PlanView` has `content: {"is":"changed","found":..}` per action. The window shows both sides: what was moved
  in and what is there now, or "nothing is there now". The native dialog repeats it. `not-changed` means the
  item is as it was: the window says so and offers the usual "Delete for good...".
- **`RestoredChanged`.** A restore action with `result: "done"` and `reason: {"kind":"changed-in-recovery"}`.
  It is a success with a note, shown with a warning icon: "Put back. Its content changed while it was in the
  recovery folder." The history shows the stored text `changed-in-recovery` the same way.
- **Needs attention.** An item with `state: "needs-attention"`, the list `needsAttention` of an
  `ActionsResultView`, and `report.needsAttention`. Recovery shows the badge "Needs attention" and, when it is
  selected: "Something is not as the journal says. SpiderCleaner does nothing with this item by itself." It
  offers "Restore..." (the engine puts it back only if the object is the one that was moved in, else the action
  is skipped with `stale` or `missing`) and "Delete changed content...". The sidebar entry Recovery carries a
  count with the label "N items need attention".
- **One source for that count.** The window takes it from `report.needsAttention` of the state and from
  nothing else. Rust keeps that list current: after a start, a refresh and a rebuild it is the engine's report,
  and after every job and every `list_recovery` it is read again from the journal (`AppCore::note_attention`),
  before the `app-state` event of that moment is sent. So the count, the list on the screen and the last event
  never disagree.
- **Unfinished states** (`intended`, `moved`, `restore-intended`, `purge-intended`) can be seen only when
  another process is in the middle of a job or the lock could not be taken. The badge is "Unfinished", the item
  cannot be chosen, and "Check again" is offered.
- **Orphans.** Listed by name below the table: "N entries in the recovery folder are not items SpiderCleaner
  knows. They are left alone."

### 12.9 Settings that are stored

| File | Content | Written |
| --- | --- | --- |
| `<app config folder>/settings.json` | `{"v":1,"automaticUpdates":true,"appearance":"system"}` | By `set_settings` |
| `<app data folder>/state.json` | `{"v":1,"lastUpdateCheckAtMs":1798100000000}` | By the updater |

Both are keyed on the identifier, so a development run has its own. A file is written as a new file next to it
and renamed over it, mode `0600`. A field that a file does not name takes its default, and a field this version
does not know is ignored: so a file written by one version is read by the next one, and what the person chose
stays (automatic updates stay off). A file that is missing, cannot be read or has another `v` gives the defaults
and is left as it is until the next write. The defaults: automatic updates on, appearance `system`.

These are the only settings. The About and Settings guide asks for no other stored value. The app has no
account, so Settings has no account card and no Account page. Limits of the engine (tree limits, plan time) are
not settings.

The window applies `appearance` with `data-theme` on the root element. `system` follows
`prefers-color-scheme`. The colours are CSS variables in one block at the top of `styles.css`. The palette
(blue, slate, gold) was approved as the brand colours on 2026-12-25, with the icon. It is not changed without
the author.

### 12.10 Updates

The Tauri updater plugin does the check, the download and the signature check. It reads the endpoint in
`tauri.conf.json` (`.../releases/latest/download/latest.json`). The app never calls the GitHub API. The window
has no part in it but showing the state and three buttons.

**The gate.** `updater.rs` asks `BuildSafety::may_act_on_real_roots()` once. False (a debug build or a
development identifier): the state is `unsupported` for good, the timer is not started, the plugin's `updater()`
is never called, and the three commands reject with `update-unavailable`. A released build without an adapter
does update: that is how it gets one.

| State | Event | Next |
| --- | --- | --- |
| (start) | the gate says no | `unsupported` |
| (start) | the gate says yes | `idle`, with `lastCheckedAtMs` from `state.json` |
| `idle`, `up-to-date`, `failed` | the timer finds automatic updates on and 24 hours since the last check | `checking` (`manual: false`) |
| `idle`, `up-to-date`, `failed`, `available` | `update_check` | `checking` (`manual: true`) |
| `checking` | no newer version | `up-to-date` |
| `checking` | a newer version, automatic updates on | `downloading` |
| `checking` | a newer version, automatic updates off | `available` |
| `checking` | the check fails | `failed` (`check`) |
| `available` | `update_download` | `downloading` |
| `downloading` | downloaded, signature good | `ready` |
| `downloading` | the download or the signature fails | `failed` (`download`) |
| `ready` | `update_restart`, no job and no confirmation open | installs, then restarts the app |
| `ready` | the install fails | `failed` (`install`) |

- The timer ticks 30 seconds after start and then every hour. A tick does something only in the row above.
  `lastUpdateCheckAtMs` is written at the end of every check, also a failed one, so a server that fails is asked
  once a day.
- With automatic updates off the app looks for a new version only when asked, and asks before it downloads
  (`available`, button "Download").
- `checking` and `downloading` ignore a second `update_check`: it answers with the current state.
- **Every step has a time limit** (`updater::LIMITS`): the whole check 30 seconds, reaching the server 30
  seconds, the longest silence of a server 60 seconds, the whole download 2 hours. The plugin's own default
  is no limit, and a connection that stood still held `checking` or `downloading` until the app was closed.
  A step that runs out ends as `failed`. From `failed` the window offers "Check now", and the timer checks
  again a day later. There is no button that cancels a download. Tests in `updater/plugin_tests.rs` run the
  real plugin on Tauri's mock runtime against a server on 127.0.0.1 that stops answering.
- `update_check` and `update_download` answer at once, with the state they left behind (usually `checking` or
  `downloading`). The work goes on in the background and its end comes with `update-state`. The window does
  not put the answer into its state: the events are the only writer after the first read, so a late answer
  cannot cover a newer event.
- The download is kept in memory. Closing the app in `ready` drops it. The next start downloads again.
- The app never restarts by itself. In `ready` the sidebar shows the button "Restart to update" and Settings
  shows the same. `update_restart` rejects with `job-running` while the job slot is not free. It takes the job
  slot itself for the install and keeps it until the process ends (`Slot::Restarting`), so no plan, run or
  reset can start while the app is being replaced. That state does not keep the app open: the exit of the
  restart goes through. A failed install frees the slot.
- **One icon in the Dock (macOS, since 0.2.1).** `PluginBackend::restart` does not use Tauri's
  `request_restart()` on a Mac: that starts the new copy while the old one still runs, and the Dock then shows
  a second icon beside the kept one (seen on the owner's Mac on 2026-12-27, the first update on macOS).
  `relaunch.rs`: `bundle_of(current_exe)` finds the `.app` folder, `start_after(pid, open_command(bundle))`
  starts `/bin/sh` in a process group of its own with a fixed script. The script gets the process number and
  `/usr/bin/open <bundle>` as arguments, waits at most 30 seconds for the process to end, then runs the
  command, up to ten times when it fails. Then the app asks for `exit(0)`, which the event loop does not
  refuse in `Slot::Restarting`. If the program is not in an `.app` folder or the shell does not start, it
  falls back to `request_restart()`. Windows and Linux use `request_restart()` as before. Tests: the helper
  on macOS and Linux (`relaunch::tests`). Seen in a real update on 2026-12-27: the author's Mac went from
  0.2.1 to 0.2.2 and the Dock kept one icon. (The update to 0.2.1 still showed two: the version that
  restarts is the old one.)
- The text of the release notes in `latest.json` is not shown. It is remote content. "What's new" shows the
  changelog that is bundled with the installed version.
- In `unsupported` Settings says "Updates are off in a development build." once, as the detail of the switch,
  in place of the sentence about the daily check that this build does not do. The switch stays and is stored.
  The rows "Check for updates" and "Restart to update" are not shown. A row "All releases" opens the release
  page (`open_link("releases")`) when `about_info` lists that link. It does since the repository exists
  (12.11).
- When the address on GitHub does not answer, a check in a released build ends in `failed` (`check`):
  "Could not check for updates."

### 12.11 About and Settings

Both screens follow one fixed layout, the same in every app of the author. It is written out here.

**Settings** is a list of groups without headings. Each row has a white symbol on a coloured rounded tile.

1. Appearance: System, Light, Dark.
2. Automatic updates (a switch, on by default, with one line of what it means). Check for updates, with the
   state as text on the right. In `available`: "Version X is available" and "Download". In `ready`: "Restart to
   update".
3. Only in sample mode: Reset sample data. Play a restart of the sample system. The path of the test folder as
   text that can be selected.
4. The last group, alone: About SpiderCleaner, with `›`.

**About SpiderCleaner** opens from that last row and from the Mac menu. It is a view inside the Settings route,
not an entry of the sidebar. Escape and a Back button lead back. Content at a centred width of 560 to 640:

1. The brand panel: a card in the dark brand colour with a corner radius of about 24, and the app icon again,
   large and at 3 to 6 percent opacity, clipped to the card. On it, centred: the icon on its rounded tile, the
   name in white, `Version X.Y.Z` in a small capsule, "Developed by Fahed Alhammadi". The icon file is used as it
   is. There is no tagline: none is approved (`tagline: null`). The version comes from `about_info`. A click on
   the capsule copies it (`navigator.clipboard.writeText`) and says "Version copied" in a status region. If the
   web view refuses the clipboard on one of the three systems, the Rust implementer adds a command for it.
2. Support: Help and documentation ↗ (`help`), Send feedback ↗ (`feedback`). No "Rate" row: the app is in no store.
3. Project: Official website ↗ (`website`, no address shown), Source code ↗ (`source`), What's new ›
   (`whats-new`).
4. Legal: Privacy policy ↗ (`privacy`), Software license › with "MIT" on the right (`license`), Third-party
   licenses › (`third-party`).
5. Footer: `© <year> Fahed Alhammadi`, with `year` from `about_info`. Nothing else.

A row is shown only when `about_info` lists its link or its document. A heading whose rows are all hidden is
hidden too. `about.rs` holds the addresses as constants behind one switch, `REPOSITORY_PUBLISHED`. It is
true since 2026-12-25: the GitHub repository and its pages exist, so `links` holds all six and About shows
every row. With the switch off `links` is empty, no link can be opened, and About shows the panel, What's
new, the two license rows and the footer. Tests check that every address is `https` on `github.com` or the
project's GitHub Pages host, and that each is the address that exists. The test of the commands does not
call `open_link` for a link that is listed: it would open the browser of the machine the test runs on.

`about_document` returns text that is built into the app: `LICENSE` and `CHANGELOG.md` with `include_str!`. The
window shows it as plain text in a scrolling view, never as HTML. "What's new" is not the whole changelog: Rust
cuts out the entry of the running version (`about::whats_new`), or the part "Unreleased" when that version
has no entry yet, and takes the Markdown signs away (headings, bullets, bold, code, links), so the person reads text. `open_link` opens the address with the opener
plugin from Rust. The window cannot pass an address.

The third-party notices are `desktop/src-tauri/THIRD-PARTY-NOTICES.txt`, written by
`scripts/third-party-notices.mjs` and built in like the other two texts. The app ships MIT and Apache code
that asks for its notice.

### 12.12 Screens

Shell: the sidebar (Applications, Leftovers, Recovery, History, Settings) and the content. The window is at
least 880 by 600. Below a width of 960 the sidebar is 64 wide and shows icons with their names as accessible
labels and tooltips. Above the content, in this order when they apply: the sample banner, the read-only banner,
the damaged-journal banner. They lie in a region with the label "Notices". Below the content, while a job
runs: the job strip with the stage, "N of M", and Cancel. A job that has no stage yet says "Preparing" and can
be cancelled like any other. While only the dialog is open there is no job and no strip: the screen that waits
says "Answer the question in the dialog."

A job that ends after the person has left the screen that started it is not lost. The notices then say "A job
ended while another screen was open." with the kind of job and its outcome (or the refusal), "Show in History"
and "Dismiss". It stays until one of the two is pressed. A job whose start this page never saw gets its own
notice (12.5).

The red notice of a refused step of the shell ("Restart to update" in the sidebar, a new journal, the sample
reset) goes away on navigation and when the step is tried again, and it has "Dismiss". A refused "Check
again" is a second notice of its own and is not hidden behind an older one.

In Applications, the note of a cancelled or refused uninstall (also the block for a missing permission, with
"Open Settings" and "Try again") stays with the application it was tried on. It is gone when another
application is opened. It is not cleared when the list is read again after a failed job.

Every screen has these states. Each has an icon, a heading and one or two sentences, never a colour alone.

| State | When | Shows |
| --- | --- | --- |
| Loading | the first call has not answered | Placeholder rows, `aria-busy`. No spinner over a list that is already shown. |
| Empty | the list is empty | The sentence of that screen, below. |
| Error | a call rejected | The text for the code and "Try again". The list that was shown stays. |
| Read-only | `readOnly: true` | The banner. Lists load. Buttons that plan or run are disabled with the reason as text. |
| Not available | mode `unavailable` | The heading "Not available in this build" (or the sentence of the other reasons) and nothing else. No sample rows. |

**Applications.**

- Header: the title, the count, Refresh. If `complete` is false: "The list may be incomplete. A part of the
  system could not be read."
- Search over name, publisher and identifier. A filter by source: "All sources" and the sources that are in
  the list. A filter "Show" (all, can be uninstalled, listed only) and a Sort menu: 13.29.
- A table: Name with the publisher below it, Version, Source (with "All users" for the machine scope, or what
  `installedFor` says where it is set: nothing more for "This user", "Not this user" for the other: 13.18), Status.
  Status is empty or the first blocker as icon and text: "Running", "Needs administrator rights", "Security
  product", "Part of the system", "SpiderCleaner itself", "Not supported yet". Since 13.27 the icon stands
  before the name. Since 13.28 there is a Size column between Source and Status, and the details show the
  size and "Data it keeps".
- A row opens the detail: at a width of 1120 or more a panel of 340 on the right, below that it takes the place
  of the list with a Back button. It shows name, publisher, version, identifier (with Copy), source, scope and
  every blocker in a sentence. The button "Uninstall..." is disabled with the reason when there is a blocker.
- Uninstall: `plan_uninstall`, then `run_plan`. While the dialog is open: "Answer the question in the dialog."
  While it runs: the stages Preflight, Uninstaller, Check, with Cancel and the line "An uninstaller that has
  started may not stop."
- Result, when `verifiedRemoved` is true: the heading "Verified removed" with a check icon, "SpiderCleaner read
  the list of applications again. <name> is no longer in it.", and the buttons "Look for leftovers" (to
  Leftovers, with this removal chosen) and "Done".
- Result, when it is false: the heading "Not removed" for `native-failed`, `cancelled` and `blocked`, and
  "Removal not verified" for `needs-restart`, `still-installed` and `inventory-incomplete`. One sentence for the
  reason, for example "The uninstaller said it was done, but the application is still in the list." For a
  failed uninstaller the exit code and its message as plain text. Always: "Leftovers are not offered, because
  the removal is not verified." The words "verified removed" and the success colour never appear here.
- Empty: "No applications were found." No match: "No application matches." with "Clear filters".
- The app never says that an uninstall was complete, only what it verified.

**Leftovers.**

- On the left the removed applications (`list_removals`), newest first, with the date. One with `canScan`
  false is shown and cannot be chosen: "Leftovers can be looked for only until SpiderCleaner is closed after
  the uninstall."
- Choosing one calls `scan_leftovers`. Candidates are in four groups, in this order:
  1. "Verified: caches and logs" (`verified-transient`).
  2. "Verified: settings and data" (`verified-app-data`), with the note "These are your settings and data of
     the application. Choose them only if you do not want them back."
  3. "Uncertain" (`uncertain`, `unknown`).
  4. "Protected" (`protected`).
- A row: a checkbox only when `selectable`, the display path, the category, the size, and a line that says why.
  The checkbox starts checked only when `preselected` is true. That is a verified cache and nothing else. Logs
  are verified and start unchecked.
- A row that cannot be chosen has no checkbox and says why in text that is always visible: "The name is close
  to the application's identifier but not exactly it." (identity `supporting`), "It could not be inspected
  completely." (`inspectionComplete` false), one sentence per contradiction ("Another installed application
  uses this identifier.", "It is a link or holds a mount point.", and so on), and for a verified row with
  `blocked` the skip reason ("It has hard links.", "It is on another volume.", "It is too large to check.").
- Footer: "N chosen, X" and "Move to recovery folder...", then `plan_cleanup` and `run_plan`. Below it:
  "Nothing is deleted. You can put it back from Recovery."
- Result: one line per action with done or skipped and the reason, and "N of M moved". Items that need
  attention link to Recovery.
- `unknown-scan`: the window scans again once by itself. `not-removed` with `still-installed`: "The application
  is installed again. Nothing is offered."
- Empty: "Nothing has been uninstalled yet. Leftovers are looked for after a verified removal." A scan without
  candidates: "No leftovers were found in the places SpiderCleaner checks."

**Recovery.**

- Header: "N items, X. Space is freed only when an item is deleted for good."
- A table with a checkbox per row: Original place, Application (`appName`, else the identifier), Category,
  Size, Moved on, State. State is empty for `committed`, else a badge with icon and text (12.8).
- Buttons, enabled by what is chosen: "Restore..." (`committed`, `needs-attention`), "Delete for good..."
  (`committed`), "Delete changed content..." (`needs-attention`). With more than 12 items chosen the two
  delete buttons are off and a line says why: "At most 12 items can be deleted at a time, so that the
  confirmation names each one. Choose fewer." (12.6).
- Results as in 12.8. A restore that was skipped: "Something is already at the original place. The item stays
  in the recovery folder." (`destination-exists`), "The folder it was in no longer exists." (`parent-missing`).
- Empty: "The recovery folder is empty."

**History.**

- `list_history(200)`, newest first: the time, the kind ("Uninstall", "Move to recovery folder", "Restore",
  "Delete for good", "Check after an unfinished job"), the application, the outcome as icon and text:
  Completed, Partly done, Failed, Skipped, Cancelled, Interrupted, Running. Only Completed looks like a
  success. Skipped (every step was skipped, each with its reason) looks like a warning, never like a failure.
- The application of a job is the one its plan names. A restore or a delete names none: then it is the
  application all its items belong to, and "Several or none" otherwise.
- A row opens its actions: the number, the action, the item as a path (`displayPath`, from the plan, or from
  the record of where the item came from), the result, the reason as text. A stored reason the window has no
  sentence for is shown as it is, as plain text.
- Read-only. No delete and no export in this step.
- Empty: "Nothing has been done yet."

**Settings and About:** 12.11.

Every text of the interface is in one module, `src/text.ts`, in English. Sentences are whole: none is put
together from parts. Dates and sizes use `Intl` with the system's language.

### 12.13 Keyboard and accessibility

- **Structure.** `nav` with the label "Main", one `main`, one `h1` per screen. Lists of data are real tables
  with `th scope`. Everything that can be pressed is a `button`. A switch is a checkbox with `role="switch"`.
- **Keys.** Tab reaches everything in reading order. In a table, Up and Down move between rows, Enter opens the
  detail, Space toggles the row's checkbox. Cmd or Ctrl with F goes to the search field, with R reads the list
  again, with 1 to 5 goes to a screen, and Cmd with comma opens Settings on a Mac. Escape closes the detail
  panel and leaves About. Escape never cancels a job: only the Cancel button does.
- **Focus.** Always visible: a ring of 2 pixels in `--focus`, at least 3:1 against what is around it. A new
  screen moves focus to its `h1`. When a native dialog has closed, focus goes back to the button that opened
  it, or to the heading of the result.
- **Announcements.** The job strip is `role="status"` and polite. It says a new stage and the end, not every
  count. An error is `role="alert"`. "Version copied" is a status.
- **Not by colour alone.** Every state, badge and outcome has an icon and a text.
- **Contrast.** WCAG AA in both themes: 4.5:1 for text, 3:1 for controls, icons that carry meaning and the
  focus ring. New colours (success, warning, danger, the brand panel) are variables in the one block of
  `styles.css`, with the measured ratios in its comment, as the existing ones are.
- **Reduced motion.** Under `prefers-reduced-motion: reduce` there is no transition and no moving placeholder.
  Progress changes without animation.
- **No inline styles.** The content security policy blocks them. A bar is a `progress` element.
- **Size.** Measured, not assumed: `desktop/tests/window-measure.mjs` walks about 110 states in each of four
  sizes (1120 by 760 and 880 by 600, each at 100 and at 200 percent zoom, so 560 by 380 and 440 by 300
  points) in Chromium with the stand-in backend. In all of them the page itself never scrolls, every control
  can be reached and no text is cut. Below 720 points of width Leftovers is one column, the Applications list
  leaves out Version and Source (the detail names both; since 13.28 Source is left out below 1120 already,
  and Size below 560), Recovery and History scroll sideways inside their
  frame, and the bar of buttons is not sticky. Below 480 points of height the notices scroll with the screen.
  CI runs the measurement in the job `window-layout` (13.21).
  The first measurement found the older sentence here to be false: at 200 percent the list shrank to one
  letter a line and the bar of buttons covered the rows. **Not measured:** a real WebKitGTK, WKWebView or
  WebView2 window. **Not supported:** larger letters without zoom. No setting of the app does that, and in an
  880 by 600 window the bar of Leftovers then covers most of the list. A screen reader was never listened
  to. Spacing uses logical properties, so a right-to-left language can follow; the interface is in English
  only.
- **Names.** A checkbox of a row is named after the row. An icon-only button has an accessible name and a
  tooltip. `↗` and `›` are decoration: the row's name says "opens in the browser" where it does.

### 12.14 The contract and its tests

| File | What it is |
| --- | --- |
| `desktop/src/ipc.ts` | The TypeScript types, the lists of values, the typed calls (`ipc`) and the event listeners (`events`). |
| `desktop/src-tauri/src/dto.rs` | The same shapes as serde types, the names of commands and events, `IpcError` and `From<EngineError>`. |
| `desktop/contract/commands.json` | The command and event names, in order. |
| `desktop/contract/enums.json` | Every list of values. |
| `desktop/contract/{state,apps,scan,plans,results,recovery,settings,updates,errors}.json` | Named cases of every shape. |
| `desktop/contract/words.json` | What both sides write as text: sizes (bytes and the text for them), and the names of the install sources and scopes. The window reads the names from this file (`text.ts`), `formatBytes` is tested against the sizes, and Rust tests hold `size_text` and the dialog's `source_text` and `scope_text` to the same file. |
| `desktop/contract/sample.json` | The leftovers of each sample application of the macOS column that uninstalls cleanly, as the window is told them. A Rust test (`src-tauri/src/sample.rs`) builds the sample system and compares; the stand-in backend plays exactly these rows, so the pictures drawn from it show what the app shows. |
| `desktop/src-tauri/src/dto/tests.rs` | Builds every case in Rust and compares the JSON. Compares every list. A `match` in the test does not compile when an enum gets a value the contract lacks. Compares the names with `build.rs` and the capability. |
| `desktop/tests/contract.test.ts` | Compares the lists and names of `ipc.ts` with the JSON, checks what the calls send, and checks the cases against the lists. |
| `desktop/tests/fixtures.ts` | The cases with their TypeScript types, for the screen tests. |

How the two sides are held together: Rust proves that it produces exactly the JSON of each case. The screens
are tested with those same cases as the answers of a fake `ipc`. A screen test never writes such an object by
hand. What this does not prove: that a TypeScript interface names every field of a case. A missing field shows
up when a screen reads it in a test.

`App` takes `ipc` and `events` as properties, as it takes `ipc` today, so every screen is tested without Tauri.

A change of the contract changes `ipc.ts`, `dto.rs`, the JSON and both tests in one step. A new command is also
added to `build.rs` and `capabilities/main.json` (the tests fail otherwise).

### 12.15 What the implementers must know

**Both.**

- IDs, never objects. The only object the window sends back is an `AppKey` it got from `list_apps`.
- No device or inode number goes to the window. A view has `bytes` and `entries`.
- `displayPath` is made by Rust. In sample mode it is `~/` and the path below the made-up home folder. The
  window never joins path parts.
- The window does not decide what may be chosen: it reads `selectable` and `preselected`.
- "Verified removed" is said only for `verifiedRemoved: true`. No text says "complete" or "100%".
- Only `completed` is a success. `partial`, `failed`, `cancelled` and `interrupted` each have their own text.

**Rust.**

- Tests run on Tauri's mock runtime with a fake `Consent` and a test folder made with `tempfile`. They cover:
  the mode decision for every pair of build kind and identifier; no sandbox is created in a release mode; a
  plan that is not waiting cannot run; a "no" discards the plan and changes nothing; a "yes" runs Rust's copy
  even when the window asked for a plan with another ID a moment later; the prompts (pure functions) for every
  plan kind, with more than 12 paths and with changed content; the reset checks of 12.3; the updater's gate.
- `NativeConsent` cannot be tested on the mock runtime. It is checked by hand in a development run on macOS and
  Linux, and the report says what was seen.
- The updater plugin stays registered in every build. The gate is in `updater.rs`.
- No command takes a path, a URL or a text to show.
- Keep `README.md` in `desktop/` in step: the section "Adding a command" now names the contract.

**As built (Rust side).**

- `observer.rs` holds the job slot too. `events.rs` is the trait the state and the updater send through, so
  both are tested without a window. `links.rs` is part of `about.rs`.
- The opener plugin is not registered. Only its function `open_url` is called, so the window has nothing to
  reach. There is no dialog plugin (12.6), and so no `tauri-plugin-fs` in the tree either.
- A test folder is used only when the app data folder is absolute and named exactly after a development
  identifier. Anything else gives `unavailable / open-failed` and creates nothing.
- `rebuild_journal` on a journal that is not damaged asks nothing: it is a reconcile and answers `done`.
- `run_plan` puts a plan back among the waiting ones when the start met a held lock (`busy`), because the
  engine did not use it up.
- `refresh_state` in `unavailable` answers with the state. It is not an error.
- `set_settings` with a change that names no field is `bad-argument`. An argument of the wrong type (an ID that
  is not 32 hex digits, an unknown link name) is refused by Tauri before the handler runs, with a plain text
  and not an `IpcError`.
- `update_restart` whose install fails sets `failed` (`install`) and rejects with `internal`.
- The Mac menu has its own "Quit SpiderCleaner" item with the usual shortcut. It asks the app to exit, and the
  exit is refused while a job runs or a confirmation is open. A test runs the exit request through the event
  loop of Tauri's mock runtime with the handler the app registers. That runtime does not hand a close request
  to the window's own handler, so the refusal to close the window is covered only through
  `AppCore::must_stay_open`, which both handlers ask. Quitting from the Dock cannot be refused (12.7).
- Buttons, what counts as a yes, and how much a dialog names: 12.6.

**As built (after the first run in a real window, 2026-12-24).**

- **Buttons on macOS.** A dialog for a step that cannot be undone gets Cancel as its first button
  (`consent::button_order`, 12.6). With Cancel first the system reports no default button and Cancel as the
  cancel button, so only a click on the other button confirms.
- **The frame follows the appearance.** `set_settings` and the start of the window give the window the theme of the
  Appearance setting (`apply_appearance`, `native_theme` in `lib.rs`): title bar and dialogs are light under
  "Light" also when the system is dark. "System" hands it back to the system.
- **The name on About** is the constant `about::APP_NAME`, not the package name, so a development run does not say
  "SpiderCleaner Dev" there. The Mac menu of a development run does.
- **The list of applications is sorted in the window**, by name at the start (13.29). The engine's order is the
  order of the system's records. The filter keeps the sources in that order.
- **A path on the screen** breaks after a slash. One name that is too long for a line breaks after a dot
  (`PathText`). The whole path is still one piece of text for a screen reader and for copying.
- **After a "no" in the dialog** the focus goes to the button that opened it, or to the new button with the same
  words when the screen has drawn the buttons again, else to the screen's main action. This runs after the
  screen has drawn, in an effect of `useRunner`.
- **The sample identifiers** lie under `com.example` (12.2). A test of the fixture checks it.
- **Seen in the window:** the four events arrive (`app-state`, `job-progress` during a slow sample uninstall,
  `navigate` from the Mac menu). `navigator.clipboard.writeText` works in WKWebView when the button is pressed
  (checked through the accessibility press of the version capsule). While a native dialog is open, macOS
  itself does not let the window close. The message for "a job is still running" was therefore not seen.
- **Open after this run:** what VoiceOver says was not listened to, only the accessibility tree was read.

**React.**

- No plugin package. Only `@tauri-apps/api` (`invoke`, `listen`), and only inside `ipc.ts`.
- Read `app_state` first and build the shell from it. Never call a list in `unavailable`.
- All colours in the one block of `styles.css`. No inline style.
- Screenshots for `screenshots/desktop` come from a development run with the sample data, banner included.
  For the pictures the run is started with another `HOME`, so that the path of the test folder in Settings and in
  the dialogs does not show a user name.

**Not in this step.** A real adapter. A `system` mode. Sizes and icons of applications. Batch uninstall. Export
or pruning of the history. A retention time for the recovery folder. Translations. The third-party notices.
The release workflow.

## 13. System adapters

> **Status:** built. The three adapters and the app's `system` mode are written, `system::KINDS` names
> `AdapterKind::System`, and a release build under the released identifier lists and uninstalls on the system it
> runs on. Sections 13.1 to 13.12 are the design as it was written before the code. Where the code differs, and
> what was really run where, is in **13.13 As built**: read that section together with the one of your system.

An adapter for a real system has two parts that never mix:

- **Logic.** Plain Rust over opened roots (`FsRoot`) and over traits for everything else. It makes every decision.
  It is compiled in every build, on every system, and is tested in debug builds against scripted command output
  and made-up folders in a sandbox. The logic for macOS is tested on Linux too.
- **Binding.** The few lines that really ask the system: start a program, read the registry, move a bundle to the
  Trash. It makes no decision. It is compiled only into a release build for its own system.

### 13.1 Layout and who owns what

| Path | Holds | Owner |
| --- | --- | --- |
| `crates/platform/src/ports.rs` | `CommandSpec`, `CommandOutput`, `CommandRunner`, `QueryError` | shared, written |
| `crates/platform/src/offer.rs` | `UninstallMethod`, `ReadOnlyReason`, `AppDetail`, `UninstallOptions`, `UninstallPreview`, `Elevation`, `AccessGap` | shared, written |
| `crates/platform/src/deny.rs` | The form of a deny rule, `denied`, `SELF_RULES` | shared, written |
| `crates/platform/src/scripted.rs` | `ScriptedRunner`, `TestClock` (feature `test-support`, dev-dependencies only) | shared, written |
| `crates/platform/src/system.rs` | Release only: `KINDS`, `SystemClock`, `RealCommandRunner` | shared, written |
| `crates/platform/src/lib.rs` | `PlatformAdapter` with three new default methods, `PlatformError` | shared, written |
| `crates/core/src/exact_id.rs` | `EXACT_ID_CLEANUP_ON_REAL_ROOTS`, `cleanup_enabled` (13.10) | shared, written |
| `crates/fsops/src/unix.rs` | `FsRoot::open_real` (release only), `FsRoot::owner_uid` | shared, written |
| `crates/adapter-macos/**` | `ports.rs`, `adapter.rs`, `deny.rs`, `real.rs`, `tests/` | macOS |
| `.github/workflows/ci.yml`, jobs `real-macos`, `real-linux`, `real-linux-app`, `real-windows` | The real tests on hosted runners (13.11, 13.13). Since 13.21 also the job `window-layout`. Since 13.26 the real macOS tests are the last steps of the macOS entry of the job `test`, and there is no job `real-macos`. | all |
| `crates/adapter-linux/**` | `ports.rs`, `adapter.rs`, `deny.rs`, `real.rs`, `tests/` | Linux |
| `crates/adapter-windows/**`, `crates/winsys/**` | The adapter, and the one crate that may call Windows | Windows |
| `crates/fsops/src/windows.rs` (new), `unsupported.rs`, the `cfg` lines of `fsops/src/lib.rs`, the target tables of `fsops/Cargo.toml` | File operations on Windows (13.7) | Windows |
| `desktop/**`, `crates/core/src/candidate.rs`, `crates/engine/src/scan.rs` | The `system` mode and "could not be read" (13.4) | app integration |

Rules that keep the three apart:

- An implementer changes only the paths of his row. A change to a shared file is asked for, not made.
- A new dependency goes into the `Cargo.toml` of the implementer's own crate with its version written out, not
  into the workspace table. Look the version up at crates.io first. `Cargo.lock` is the one file all three change:
  whoever joins the work takes one side and lets `cargo check` add the missing entries again.
- The root `Cargo.toml` already lists all four new crates. Nobody needs to touch it.
- Each file's first lines say what belongs in it. `ports.rs` of an adapter crate is its owner's to change: only
  that crate uses it. The signatures in this section are the starting point, not a fence.

### 13.2 The gate, for adapters

What exists only in a release build, and the test that a debug build cannot name it:

| Name | Also needs | Proof |
| --- | --- | --- |
| `spidercleaner_fsops::FsRoot::open_real` | a `RealRoots` permit, an absolute folder that is no link | `compile_fail` doc test in `fsops/src/lib.rs` |
| `spidercleaner_platform::system` | `RealCommandRunner::new` takes only a `RealRoots` permit | `compile_fail` doc test in `platform/src/lib.rs` |
| `spidercleaner_adapter_macos::real` | `target_os = "macos"` | `compile_fail` doc test in the crate's `lib.rs` |
| `spidercleaner_adapter_linux::real` | `target_os = "linux"` | the same |
| `spidercleaner_adapter_windows::real` | `target_os = "windows"` | the same |

`spidercleaner_winsys::start` (Windows) and the app's `spidercleaner_lib::system_mode` follow the same rule and
have the same kind of test: seven names in all. Each of the doc tests has a twin that must compile, so the failure is known to come from the missing name.
In a release build for the right system the same lines must compile, and the test says so (`build.rs` of each
crate tells the documentation which build it is). All were run in both kinds of build on Linux, the two of
winsys and of `adapter-windows` also on Windows. The release variant of `adapter-macos` (the lines that must
compile on macOS) had only been compiled by clippy on the Mac when this was written. CI runs it on a hosted
runner since the first push (13.24).

What follows for a debug build, in types:

- It has no real root: `open_real` does not exist. Every root it can open is a sandbox with its marker file.
- It has no `RealRoots` permit: `BuildSafety::real_roots_permit` refuses.
- It cannot start a program of the system through our code: the only `CommandRunner` it can name is the scripted
  one, and that one starts nothing.
- A sandbox root takes only a sandbox permit and a real root only a real-roots permit. The scripted runner takes
  only a sandbox permit and the real runner only a real-roots permit. So the two worlds cannot be mixed in a
  release build either: a real permit cannot drive a script, and a sandbox permit cannot drive the system.
- The engine's own check stays: in a debug build it opens only for `AdapterKind::Fixture` on a sandbox root. The
  adapters of this section say `AdapterKind::System` always, so a debug build cannot run one through the engine,
  not even over a script. Their logic is tested through the `PlatformAdapter` methods directly. The whole flow
  through the engine is tested in release test builds on the test machines (13.11).

**Rules every adapter keeps.** Each needs a test.

1. Every method that changes something takes `&MutationPermit` and compares its scope with the mode of the
   adapter's root first: `PermitMismatch` otherwise.
2. A changing step goes through `CommandRunner::act` or through the one changing method of the system trait
   (`MacSystem::trash_bundle`, `WinSystem::launch`). `query` is used only for commands that cannot change anything.
3. No adapter deletes, moves or writes a file itself. The only thing it ever does is start the system's own
   uninstall for one application. There is no second method when the first fails.
4. A value that came from the system (a path in the registry, a package name, a bundle name) is checked against a
   strict form before it becomes an argument, and is never joined into a command line.
5. An error while reading is never turned into "nothing is there". It makes the inventory incomplete
   (`complete: false`) or the application read-only.
6. `inventory` gives every reading a higher `generation`.
7. `native_uninstall` reads the list again by itself before it acts and refuses an application that is blocked
   now (`Blocked`), whatever the record it was handed says.

### 13.3 The shared seam

```rust
// spidercleaner_platform::ports
pub struct CommandSpec { pub program: PathBuf, pub args: Vec<String>, pub env: Vec<(String, String)>,
    pub timeout_ms: Option<u64>, pub max_output_bytes: u64 }
impl CommandSpec { pub fn new(program, args) -> Self;        // env LC_ALL=C only, 30 s, 4 MiB per output
    pub fn env(self, name, value) -> Self; pub fn timeout_ms(self, Option<u64>) -> Self;
    pub fn max_output_bytes(self, u64) -> Self; }
pub enum CommandEnd { Exited(i32), Signalled, TimedOut, Cancelled }
pub struct CommandOutput { pub end: CommandEnd, pub stdout: Vec<u8>, pub stderr: Vec<u8>, pub truncated: bool }
pub enum CommandError { NotAbsolute, NotFound, PermissionDenied, PermitMismatch, Spawn(io::ErrorKind), NotScripted }
pub trait CommandRunner: Send + Sync {
    fn query(&self, spec: &CommandSpec) -> Result<CommandOutput, CommandError>;
    fn act(&self, permit: &MutationPermit, spec: &CommandSpec, cancel: &CancelToken)
        -> Result<CommandOutput, CommandError>;
}
pub enum QueryError { NotPresent, PermissionDenied, BadAnswer(String), Failed(String), NotImplemented }

// spidercleaner_platform (lib.rs): three more methods of PlatformAdapter, each with a default
fn detail(&self, app: &AppKey) -> Result<AppDetail, PlatformError>;                  // default: Unsupported
fn prepare_uninstall(&self, app: &AppKey, options: &UninstallOptions)
    -> Result<UninstallPreview, PlatformError>;                                     // default: Unsupported
fn access_gaps(&self) -> Vec<AccessGap>;                                            // default: empty
fn known_elsewhere(&self, app: &AppKey) -> Result<bool, PlatformError>;             // default: Ok(false), see 13.13

// spidercleaner_platform::system, release builds only
pub const KINDS: &[AdapterKind];
pub struct SystemClock;                                      // impl spidercleaner_core::Clock
pub struct RealCommandRunner;
impl RealCommandRunner { pub fn new(permit: &MutationPermit) -> Result<Self, PlatformError>; }

// each adapter crate, in `real`, release builds for its system only
pub fn open(home: Arc<FsRoot>, permit: &MutationPermit, clock: Arc<dyn Clock>)
    -> Result<Arc<dyn PlatformAdapter>, PlatformError>;
```

- **A program is named by a fixed absolute path.** Nothing is looked up in `PATH`, nothing goes through a shell,
  and the child inherits no variable: it gets exactly `env`. Standard input is closed.
- **`query` and `act` are two doors.** A reading command that runs out of time is stopped. A changing command is
  never stopped by the runner, not by a cancel and not by its time limit: a half-finished uninstall is worse than
  a slow one. `act` reads the cancel request once, before the start, and then answers `Cancelled` without
  starting anything. `TimedOut` from `act` means "it may still be running": only a new look at the system says
  what it did.
- **The clock** is `spidercleaner_core::Clock`. An adapter never reads the time any other way. There is no sleep
  in the logic: where it must wait (Windows), the wait is a method of its system trait, and a test returns at once.
- **System queries** that are not a file read and not a command are one trait per system, in that crate's
  `ports.rs`: `MacSystem`, `WinSystem`. Linux needs none: everything comes from command output.
- **`prepare_uninstall`** is how the confirmation learns what an uninstall will do. The app layer calls it right
  before it plans, with the options the person chose. The adapter keeps its own copy for `PLAN_TTL_MS`. Where the
  answer matters (apt), `native_uninstall` starts only with a kept preview (`NotPrepared` otherwise), works the
  answer out again right before it acts and refuses with `PreviewChanged` when it differs. The plan and its
  digest do not cover the preview. That is accepted because the preview never leaves Rust: the window sends the
  application's key and one boolean.
- **`ScriptedRunner`** answers a command with what the test scripted for exactly that program and those
  arguments, records every call, and answers `NotScripted` for anything else. A test therefore sees every
  command its adapter would start, and asserts the exact arguments of the changing one.

### 13.4 The `system` mode of the app

Owner: app integration. It starts when one adapter can really list applications, and it is the step that adds
`AdapterKind::System` to `system::KINDS`.

**The mode.** `decide_mode` gets a third answer, `System(platform)`, only for `may_act_on_real_roots()`. All of
its code is in one new file, `desktop/src-tauri/src/system_mode.rs`, declared with
`#[cfg(not(debug_assertions))]`. It is the only file of the app that asks for a real-roots permit and that names
`spidercleaner_platform::system` or a `real` module. The test `a_debug_build_has_no_way_to_a_real_adapter` keeps
its list of files and its three needles, and the new file is not put on that list. A second test, in a debug
build, checks that the file's module does not exist.

**Opening.**

1. `home` = the user's home folder from Tauri (`app.path().home_dir()`): the profile folder on Windows.
2. `permit = safety.real_roots_permit()?`, then `FsRoot::open_real(&home, &permit)`. This root is the engine's
   root, and `PlatformAdapter::home()` is the empty path.
3. `spidercleaner_adapter_<system>::real::open(home_root, &permit, clock)`. `NotImplemented` gives today's state,
   `unavailable` with `no-adapter`. Any other error gives `unavailable` with `open-failed`. Nothing is created.
4. The data folder (below) must lie below `home`: its path with `home` taken off the front becomes the
   `RelPath` for `EngineConfig`. If it does not (a redirected data folder), the state is `open-failed`. Missing
   levels are created through the root with the permit (`create_private_dir`), never with `std::fs`.
5. `Engine::open(EngineConfig::new(data), adapter, safety.real_roots_permit()?, ports)`.

A full disk, or a full quota, in step 4 or 5 gives `unavailable` with `disk-full`, not `open-failed`
(`sample::fs_refusal` and `sample::open_refusal`, which the sample mode uses too, so the two modes cannot
differ). Every other failure of these steps is `open-failed`.

| System | Engine root | Data folder (`engine.lock`, `spidercleaner.db`, `recovery/`) |
| --- | --- | --- |
| macOS | `~` | `~/Library/Application Support/io.spidercleaner.desktop/data` |
| Linux | `~` | `~/.local/share/io.spidercleaner.desktop/data` (`$XDG_DATA_HOME` when it is set and below `~`) |
| Windows | `%USERPROFILE%` | `%LOCALAPPDATA%\io.spidercleaner.desktop\data`, not the roaming folder |

`settings.json` and `state.json` stay where they are (12.9), outside `data`.

**Other roots.** The adapters open more roots for reading only: `/Applications` and `~/Applications` on macOS,
`/usr/share/applications` on Linux. They are opened with `open_real` in the adapter's `real` module. The engine
never sees them, and nothing in them is ever changed through a root.

**One volume.** The recovery folder is in the data folder, so it is on the volume of the home folder. A leftover
on another volume is shown and blocked with `cross-volume`, as built. There is no recovery folder per volume in
this step. The data folder is named exactly like our own identifier inside a place of the exact-identifier
table on macOS (`Library/Application Support/<id>`): the scan leaves it out by identity, as built, and the deny
list names SpiderCleaner besides.

**What the window shows.** These are changes of the contract (12.14) and are made in one step by the owner of
this piece:

- **Read-only entries.** The Status column keeps the first blocker, with the texts of 12.12. `AppView` gains
  `readOnly: ReadOnlyReason[]` and `method`, from `PlatformAdapter::detail`. The detail panel shows one whole
  sentence per reason and no Uninstall button:

  | Reason | Sentence |
  | --- | --- |
  | `app-store` | "Installed from the App Store. Remove it in Finder: open Applications and move it to the Trash." (macOS 26 has no Launchpad. Apple's App Store guide has the way through Finder for macOS 15 and for 26.) |
  | `not-owned-by-user` | "This application belongs to the system or to another user. SpiderCleaner does not ask for administrator rights on macOS." |
  | `installed-by-package` | "An installer package put this application here and may have put files in other places. Use the uninstaller of its maker." |
  | `homebrew` | "Homebrew manages this application. Remove it with Homebrew." |
  | `system-extension` | "This application holds a system extension. macOS takes that out only when the application is removed in Finder or by its own uninstaller. Remove it there." |
  | `duplicate` | "This application is installed more than once. SpiderCleaner cannot tell the copies apart." |
  | `snap` | "Snaps are listed only. Remove it in the App Center." |
  | `flatpak-system-wide` | "This Flatpak is installed for all users. Only Flatpaks of your own user can be removed here." |
  | `essential-package` | "The system needs this package." |
  | `held-package` | "This package is on hold in the package system, so it is not changed. Release the hold first if you want to remove it." |
  | `would-remove-others` | "Removing this package would also remove other packages. SpiderCleaner does not do that." |
  | `msix` | "Apps from the Microsoft Store are listed only. Remove it in Settings, Apps." |
  | `no-uninstaller` | "This entry names no uninstaller." |
  | `unsafe-uninstall-command` | "SpiderCleaner could not read the uninstall command of this entry safely, so it does not run it. Remove it in Settings, Apps." |
  | `elevated-process` | "SpiderCleaner is running with administrator rights. An application that is installed for your user only is not uninstalled then. Start SpiderCleaner without administrator rights." |
  | `not-installed-for-this-user` | "Windows Installer has this product for another user of this computer, or its entry is left over. It is not installed for your user, so it cannot be removed from here. The user who installed it can remove it." (13.18) |
  | `running` | "The application is running. Quit it first. SpiderCleaner does not close applications." |
  | `denied` | the sentences of 12.12 for the blocker |

- **The uninstall dialog** gains what `UninstallPreview` says, written by Rust from its own copy. One sentence
  for the method ("SpiderCleaner moves the application to the Trash. You can put it back from there until you
  empty the Trash."; "SpiderCleaner asks apt to remove these packages:" and the exact list; "The uninstaller of
  the application opens. Follow its windows."), one for `elevation` ("The system asks for your password once.";
  "The uninstaller may ask for administrator rights by itself."), and for apt with the option chosen: "Settings
  of the package for the whole system are removed too. Settings in your home folder are not touched."
- **The option** "Also remove system settings" is a checkbox on the detail panel, shown only for
  `method: "apt-remove"`. `plan_uninstall` takes `options: { removeSystemSettings: bool }`. It calls
  `prepare_uninstall`, then `Engine::plan_uninstall`.
- **Places that could not be read.** `LeftoverScan` gains `unreadable: Vec<PlaceId>`: the engine's scan records a
  place whose folder gave `PermissionDenied` where it skips it without a word today (the last limit of section 11). The
  Leftovers screen then says, above the list and with an icon: "Could not be read: <path>. SpiderCleaner does
  not know whether leftovers are there." It never says "No leftovers were found" while that list is not empty.
  On macOS the same notice explains Full Disk Access in two sentences and has the button "Open Settings".
- **A refused uninstall.** `native_uninstall` answers `PlatformError::Access(gap)`. It becomes the error code
  `permission-needed` with the gap as its detail. The result says "Not removed. macOS did not let SpiderCleaner
  move this application.", explains App Management in two sentences, and has "Open Settings" and "Try again".
- **"Open Settings"** is a new command `open_settings(gap)`. Rust opens `AccessGap::settings_url()`, a fixed
  text, with the opener. The window cannot pass an address.
- **Nothing is asked for ahead of need.** There is no screen about permissions at start, no "Skip" and no
  probing. A gap is explained where it showed, and the rest of the app keeps working.
- **An incomplete list** uses the sentence that exists (12.12).
- `preview-changed` and `not-prepared` are two more error codes: "What would be removed has changed since you
  confirmed. Nothing was removed. Try again."
- The sample banner is not shown. No text says "complete" or "100%".

### 13.5 macOS (15 or later)

**Roots.** `MacRoots { home, applications, user_applications }`. `/Applications` is opened as its own root. A
missing `~/Applications` is usual and leaves the inventory complete. A `/Applications` that cannot be opened
makes it incomplete.

```rust
pub trait MacSystem: Send + Sync {
    fn current_uid(&self) -> u32;
    fn running_apps(&self) -> Result<Vec<RunningApp>, QueryError>;       // bundle identifier and bundle path
    fn installed_by_package(&self, place: &BundlePlace) -> Result<bool, QueryError>;   // pkgutil --file-info
    fn cask_app_names(&self) -> Result<Vec<String>, QueryError>;         // "Name.app" of each Homebrew cask
    fn trash_bundle(&self, permit: &MutationPermit, place: &BundlePlace, expect: FileIdentity)
        -> Result<(), TrashError>;
}
pub enum TrashError { PermissionDenied, NotFound, IdentityChanged, Other { domain: String, code: i64 }, NotImplemented }
```

**Inventory.** In each of the two roots: a folder whose name ends in `.app`, and the same one level down inside
every other folder. A link is never a bundle and is never followed. Per bundle `Contents/Info.plist` is read
through the root (at most 1 MiB) and parsed with the crate `plist`: `CFBundleIdentifier` is the ID, the name is
`CFBundleDisplayName`, else `CFBundleName`, else the file name without `.app`, the version is
`CFBundleShortVersionString`, else `CFBundleVersion`. A bundle without a usable identifier is not listed. There
is no publisher: reading the signature is not part of this step.

| What is found | Source | Scope | Offered |
| --- | --- | --- | --- |
| Bundle in `/Applications`, owned by the user, no App Store receipt, no package, not a cask | `AppBundle` | `Machine` | yes |
| The same in `~/Applications` | `AppBundle` | `CurrentUser` | yes |
| `Contents/_MASReceipt/receipt` exists | `AppBundle` | as above | no: `AppStore` |
| Owner is not the current user (`FsRoot::owner_uid`) | `AppBundle` | as above | no: `NotOwnedByUser` |
| `installed_by_package` says yes | `PkgReceipt` | as above | no: `InstalledByPackage` |
| `installed_by_package` cannot say (an error, a timeout) | `AppBundle`, the key does not change | as above | no: `InstalledByPackage` |
| File name is one of `cask_app_names` | `Homebrew` | as above | no: `Homebrew` |
| The same key twice | as found | as found | no, all copies: `Duplicate` |
| Hit of `SELF_RULES` or `MACOS_RULES` | as found | as found | no: `Denied` |

`installed_by_package` is asked only for a bundle that would otherwise be offered. **As built:** a clear answer
is kept in memory per bundle, by its place and file identity, for the life of the adapter (`PackageAnswers`
in `scan.rs`). A reading of the whole list starts `pkgutil` only for a bundle that is new or was replaced.
`detail`, `preflight`, `prepare_uninstall` and `native_uninstall` ask anew for the one application they are
about, so a kept answer is corrected before anything is decided. An error is never kept: the next reading
asks again. Nothing is written to disk. Homebrew casks are read-only in this step, all of them.

**Uninstall** (`UninstallMethod::MacTrash`, `Elevation::None`):

1. Preflight reads the list again. Running (the identifier, compared without letter case, or the bundle path,
   is in `running_apps`): blocker `Running`. A list of running applications that cannot be read counts as
   running. SpiderCleaner never asks an application to quit.
2. `native_uninstall` checks the permit against the root, the cancel request, the blockers and "running" again,
   and reads the bundle's identity.
3. `trash_bundle`. The binding checks the identity once more and calls
   `NSFileManager.trashItemAtURL:resultingItemURL:error:`. This is the uninstall of macOS. The bundle stays in
   the Trash and can be dragged back. Whether Finder also offers "Put Back" for a bundle moved this way was
   not seen, and is not promised. Nothing is deleted, and nothing else is tried when it fails.
4. Look again: the place is empty, or holds another object, gives `Succeeded`. The engine then reads the
   inventory and decides whether the removal is verified.

A bundle is never put into our recovery folder. Recovery is for leftovers. The Trash is where the system keeps a
removed application, and the dialog says so.

**Permissions.**

- **App Management.** The system refuses the move of another developer's application without it. The binding
  maps Cocoa error 513 to `TrashError::PermissionDenied`, the logic to `PlatformError::Access(MacAppManagement)`
  and remembers the gap for `access_gaps`. There is no way to ask the system for it and no probing. Full Disk
  Access includes it.
- **Full Disk Access.** Without it the data of other applications in `~/Library/Containers` is closed. Whether
  macOS refuses to list the folder or only the inside of each container was **not seen on a Mac**. The scan
  handles both: a folder that cannot be listed, and an entry in it that cannot be opened, both name the place
  as unreadable (13.4, 13.13). macOS may show a question of its own on the first look. `~/Library/Group Containers` is not in the exact-identifier table, because its folders
  are named after a team and a group, not after an application. It is not searched.

**The binding** needs no `unsafe` in our crates. Checked by compiling with `unsafe_code = "forbid"`:
`objc2-foundation` 0.3.2 (`NSFileManager::trashItemAtURL_resultingItemURL_error`) and `objc2-app-kit` 0.3.2
(`NSWorkspace::runningApplications`, `bundleIdentifier`, `bundleURL`). Both are already in the tree through
Tauri. So macOS gets no crate of its own for system calls. Only the compile was checked: no bundle was moved.

**Known gap.** The system call takes a path. Between the last identity check and the call another process of
the same user could put another object at that path. The binding therefore compares the identity of the object
at the returned Trash address with `expect`. If they differ it answers `TrashedOther` with that address, and the
logic reports a failed uninstall that names the object that is now in the Trash. Nothing is lost: it can be put
back. (`IdentityChanged` means only "nothing was moved".)

### 13.6 Linux (Ubuntu 26.04 and 24.04, Debian 13)

**Ports.** `LinuxPorts { home, desktop_files, runner, tools, user_env }`. `ToolPaths::standard()` is
`/usr/bin/dpkg-query`, `apt-get`, `dpkg`, `flatpak`, `snap`, `pkexec`. There is no `apt-mark`. A tool that is
not there (`CommandError::NotFound`) is an answer: that kind of application does not exist here.

**Inventory.** All commands through `query`, with `LC_ALL=C`. One exception, as built: `flatpak` (the list and
the uninstall) runs with `LC_ALL=C.UTF-8`. In the C locale flatpak 1.14 and 1.16 printed every letter outside
ASCII of a name or a version as `?` (seen in a real run). `C.UTF-8` exists on all three systems.

1. `dpkg-query -W -f '${binary:Package}\t${Version}\t${db:Status-Abbrev}\t${Essential}\t${Protected}\t${Priority}\t${Maintainer}\t${Installed-Size}\n'`.
   Only rows with the status `ii`. A package in the state `rc` (removed, settings kept) is not installed.
   The last field is the size (13.28). It is the one field that may be empty.
2. `dpkg-query -S '/usr/share/applications/*.desktop'`: which package owns which desktop file. Lines for a
   diversion and lines that name more than one package are left out.
3. Each such file is read through the `desktop_files` root (at most 256 KiB). It counts when its
   `[Desktop Entry]` has `Type=Application` and not `NoDisplay=true`. An application is a package with at least
   one such file. Its name is the `Name=` of the first one by file name.
4. `flatpak list --app --columns=application,name,version,branch,arch,installation,size`. The last column
   is the size as flatpak prints it for people (13.28).
5. `snap list --color=never --unicode=never`. Rows with `base`, `core`, `snapd` or `gnome-` platform in the notes are parts of
   snap itself and are left out.

| What is found | Source | Scope | ID | Offered |
| --- | --- | --- | --- | --- |
| Package with a desktop file | `Deb` | `Machine` | the package name, as `${binary:Package}` gives it | yes: apt is asked, dpkg removes through pkexec |
| The same, essential, protected, priority `required`, `important` or `standard` | `Deb` | `Machine` | | no: `EssentialPackage` |
| The same, hit of `SELF_RULES` or `LINUX_RULES` | `Deb` | `Machine` | | no: `Denied` |
| Flatpak, installation `user` | `Flatpak` | `CurrentUser` | the application ID | yes, no password |
| Flatpak, any other installation | `Flatpak` | `Machine` | the application ID | no: `FlatpakSystemWide` |
| Snap | `Snap` | `Machine` | the snap name | no: `Snap` |

The inventory is incomplete when `dpkg-query` fails, when the desktop folder cannot be opened, or when `flatpak`
or `snap` exists and fails.

**apt uninstall** (`UninstallMethod::AptRemove`, `Elevation::SystemPrompt`). **The changing command is no
longer apt: see "Linux, as built" in 13.13.** apt answers the simulation, `dpkg --remove` does the removal.
The closing paragraph below is the first design and is kept for the reasoning only.

1. **Names are checked first.** A package name must fit `[a-z0-9][a-z0-9+.-]+` with an optional `:architecture`.
   Anything else is not listed. So no argument can start with `-`.
2. **`prepare_uninstall` simulates**, without any rights: `apt-get -s remove <package>`, or `-s purge` with the
   option. It reads the `Remv` and `Purg` lines. Any `Inst` or `Conf` line, or any removed package other than the
   one asked for, makes the application read-only: `WouldRemoveOthers`. The preview lists exactly what the
   simulation named.
3. **Unused dependencies stay.** `--auto-remove` is never passed. In the test container
   `apt-get -s remove --auto-remove gnome-calculator` named 520 packages, because it also takes everything that
   was already unused before. The dialog says: "Packages that only this application needed stay installed. The
   system can remove them later." This is stricter than the plan, which allowed the package's own dependencies.
4. **`native_uninstall` simulates again** and compares the list and the version with the kept preview:
   `PreviewChanged` when they differ.
5. **The one changing command**, through `act`, without a time limit:
   `/usr/bin/pkexec /usr/bin/dpkg --remove <package>` (or `--purge`). `apt-get` only ever runs with `-s`,
   without rights. (The first design ran `apt-get -y remove` through `pkexec` here. "Linux, as built" in 13.13
   says why that was given up.) polkit shows the system's own password dialog once. SpiderCleaner never sees,
   asks for or stores a password, and nothing else is ever run through `pkexec`.
6. **Then dpkg is asked again** by the engine's new inventory.

apt has nothing that ties the real run to the simulation. The second simulation right before the run narrows the
gap and does not close it. This is said here and in `docs/safety.md` when the adapter is written.

**Flatpak** (`UninstallMethod::FlatpakUser`, `Elevation::None`):
`flatpak uninstall --user --noninteractive -y <id>/<arch>/<branch>`. Never `--delete-data`, never a runtime.
What it leaves in `~/.var/app/<id>` is the one exact-identifier place of Linux, and the engine handles it.

### 13.7 Windows 11

```rust
pub enum Hive { LocalMachine64, LocalMachine32, CurrentUser }
pub struct EntryKey { pub hive: Hive, pub name: String }
pub struct RawEntry { pub key: EntryKey, pub display_name, pub display_version, pub publisher,
    pub uninstall_string, pub install_location, pub parent_key_name, pub release_type: Option<String>,
    pub system_component: bool, pub windows_installer: bool }
pub enum DirState { Gone, Empty, NotEmpty, Unknown }
pub enum Launch { Msi { product_code: String }, Program { program: String, args: Vec<String> } }
pub struct WaitLimits { pub poll_ms: u64, pub limit_ms: u64 }
pub enum RunEnd { Exited(i32), StillRunning, Cancelled }
pub trait WinSystem: Send + Sync {
    fn uninstall_entries(&self) -> Result<Vec<RawEntry>, QueryError>;
    fn entry_exists(&self, key: &EntryKey) -> Result<bool, QueryError>;
    fn msix_packages(&self) -> Result<Vec<MsixPackage>, QueryError>;
    fn dir_state(&self, path: &str) -> DirState;
    fn launch(&self, permit: &MutationPermit, launch: &Launch, cancel: &CancelToken, limits: WaitLimits)
        -> Result<RunEnd, LaunchError>;
    fn sleep_ms(&self, ms: u64);
}
```

**Inventory.** The three uninstall keys: `HKLM` in the 64-bit view, `HKLM` in the 32-bit view, `HKCU` once (it
has one view, so reading it twice would list every entry twice). Not shown: `SystemComponent = 1`, an entry with
`ParentKeyName`, an entry without `DisplayName`, an entry with `ReleaseType` (updates). `QuietUninstallString`
is never read.

| What is found | Source | Scope | ID | Offered |
| --- | --- | --- | --- | --- |
| `WindowsInstaller = 1` and the key name is a product code `{...}` | `Msi` | by hive | the product code | yes |
| Any other entry of `HKLM`, 64-bit view | `UninstallEntry` | `Machine` | the key name | if its command can be read |
| The same in the 32-bit view | `UninstallEntry` | `Machine` | `WOW6432Node\<key name>` | the same |
| Entry of `HKCU` | `UninstallEntry` | `CurrentUser` | the key name | the same |
| MSIX package of the user, not a framework, removable | `Msix` | `CurrentUser` | the family name | no: `Msix` |
| Hit of `SELF_RULES` or `WINDOWS_RULES` | as found | as found | | no: `Denied` |

A `Machine` entry gets no `NeedsAdmin` blocker: its uninstaller asks by itself.

**From an uninstall string to a `Launch`.** Pure code, and the most tested part. The registry is text any
program could have written. **Two rules below changed after the review, see "Windows, as built" in 13.13:** a
string that names a product code no longer becomes `Launch::Msi`, and everything below the folder of Windows is
refused.

- An MSI product is always `Launch::Msi` with the product code of its key name, whatever its string says.
  `MsiExec.exe /X{code}` and `/I{code}` in another entry become `Launch::Msi` too. The binding starts
  `msiexec.exe` from the system folder with `/x {code}` and no quiet switch.
- Otherwise the string must be one program and its arguments: a quoted absolute path, or an unquoted one that
  ends at the first `.exe`. The arguments are separated by the rules of Windows command lines.
- Refused (`UnsafeUninstallCommand`): a path that is not absolute, a network path, a `%variable%`, a control
  character, a program that is not an `.exe`, and `cmd`, `powershell`, `pwsh`, `wscript`, `cscript`, `mshta`,
  `rundll32`, `regsvr32` or `reg` as the program.
- No path from the registry is ever deleted, moved or written. `InstallLocation` is only looked at.

**Starting and waiting.** The uninstaller's own windows run. SpiderCleaner never starts anything "as
administrator". The binding starts the program normally and puts it into a Job Object, so that a copy the
uninstaller makes of itself in the temp folder is waited for too. If Windows says the program needs more rights
(error 740), the binding starts it once more through the shell with the plain "open" action: then the system's
own prompt appears, because the uninstaller asks for it. A "no" there (error 1223) is `RunEnd::Cancelled`. An
elevated program cannot be put into our job, so for it only the registry is watched. After `launch` returns the
logic asks `entry_exists` every `poll_ms` until the key is gone or `limit_ms` has passed (30 minutes: a person
may be reading the uninstaller's windows).

**Outcome.** The key is gone and the install folder is `Gone` or `Empty`: `Succeeded`. The key is gone and the
entry named no folder: `Succeeded` too, and then only the entry was checked. The Applications screen says so
on Windows. The key is gone and files remain: this was `Failed` in the design. As built it is `Succeeded`, and the
folder is what the leftover scan shows (13.14). A folder that cannot be read is still `Failed`. The key is still
there after the limit: `Failed`. Exit codes 3010 and 1641: `NeedsRestart`. 1602 and `RunEnd::Cancelled`:
`Cancelled`. `DirState::Unknown` never counts as gone.

**Crates.** `windows-registry` 0.101.0 reads both views without `unsafe` in our code (`wow64_32`, `wow64_64`), so
the registry code is in the adapter's `real` module. `win32job` 2.1.0 gives Job Objects. Both compiled for
Windows in a spike with `unsafe_code = "forbid"`. The start through the shell (`ShellExecuteExW`) has no safe
wrapper: it goes into `crates/winsys`, the one crate where `unsafe` may be allowed, behind safe functions. The
plan named the crate `fsops-win` and meant file operations. It is `winsys` here, because what needs `unsafe` on
Windows turned out to be the start of a program, not the files.

**File operations** (the first design. Section 13.14 is what is built: the move and the purge exist). The engine cannot open on Windows today: fsops answers `Unsupported` for every root, and the
engine needs a root for its own lock, database and journal. `cap-std` and `cap-fs-ext` build for Windows and
give directory handles, `open_dir_nofollow` and file identity without `unsafe` (compiled in the same spike).
So `crates/fsops/src/windows.rs` is a port of `unix.rs` over them, with two functions that stay `Unsupported`:
`rename_noreplace` and `PrivateDir::remove_tree`. The engine then opens, lists and uninstalls. **Cleanup stays
switched off on Windows in this step**, and honestly so: the exact-identifier table has no row for Windows, so
no leftover is ever offered, and a move would answer `Unsupported` if one were. A rename by handle that never
replaces needs `SetFileInformationByHandle`, which is `unsafe`. It belongs to the step that gives Windows its
first place row.

**MSIX.** Listing needs the package manager of Windows (WinRT). If that cannot be done simply and safely,
`msix_packages` answers `NotPresent`, MSIX apps are not listed, and the Applications screen says so on Windows.

### 13.8 What an adapter answers

`native_uninstall` says what the system's own uninstaller said. It is a claim. Only the engine's new inventory
makes a removal verified.

| What happened | Answer |
| --- | --- |
| The uninstall ran, and the adapter's own look finds the application gone | `Ok(Succeeded)` |
| The cancel request was seen before anything started | `Ok(Cancelled)` |
| The person said no to the system's own prompt (pkexec exit 126: a pressed Cancel and nothing else, Windows error 1223, MSI 1602) | `Ok(Cancelled)`. On Linux only when dpkg, asked again, says that the package is as it was (13.13, "What `pkexec` ends with"). |
| The system wants a restart to finish (Windows 3010, 1641) | `Ok(NeedsRestart)` |
| The uninstaller ended with an error | `Ok(Failed { exit_code: Some(code), message })`, the message from its error output, at most 2000 characters |
| No prompt could be shown, or the request was refused (pkexec exit 127) | `Ok(Failed { exit_code: Some(127), .. })`. The message is one of three sentences, chosen by pkexec's own words: "Not authorized" (a wrong password, a closed terminal prompt, a rule that says no), no agent in the session, or anything else. "Nothing was changed." follows only when dpkg, asked again, says that the package is as it was. |
| pkexec ended with 126 or 127, and the package is gone, dpkg's note about its removal came or went, or dpkg could not be asked | `Ok(Failed { exit_code: Some(126 or 127), .. })` with what was seen and "Not verified". Never `Cancelled`, never "Nothing was changed". |
| It ended, and the application is still there | `Ok(Failed { exit_code, message })` |
| The wait ran out and something may still be running | `Ok(Failed { exit_code: None, message })`: not verified |
| Blocked now: running, denied, not the user's | `Err(Blocked(reason))`, nothing was started |
| Not in the list any more | `Err(NotFound)` |
| A permission of the system is missing | `Err(Access(gap))`, nothing was changed |
| No preview, or the preview no longer holds | `Err(NotPrepared)`, `Err(PreviewChanged)`, nothing was started |
| The permit does not fit the root | `Err(PermitMismatch)` |

`ReadOnlyReason::block_reason` maps the fine reasons to the six blockers the engine records, so the record of an
application and its detail can never disagree. The contract of 12.14 is not changed by the adapters.

### 13.9 Deny lists

A deny list is data: `DenyRule { field: Id | Name | Publisher, how: Equals | StartsWith | Contains, text, reason }`.
`denied(lists, id, name, publisher)` gives every reason, compared without letter case. `SELF_RULES`
(SpiderCleaner by identifier and by name) comes first on every system. Each system's own list is in its crate:
`MACOS_RULES` (Apple's own applications, security products), `LINUX_RULES` (the web view and toolkit
SpiderCleaner runs on, the package system, the desktop shell, security products), `WINDOWS_RULES` (the WebView2
Runtime, Edge, runtimes and parts of Windows, drivers, security products).

- A list only ever blocks. An application is never offered because a list does not name it.
- A list is the second barrier. The first is structural on every system: the owner and the receipts on macOS,
  the fields of dpkg and the simulation on Linux, `SystemComponent` and `ParentKeyName` on Windows.
- A new line needs a test. Each list is checked for its form (`well_formed`).
- The lists are short and will miss products. That is said, not hidden: the app never says a list is complete.

### 13.10 The switch of the exact-identifier rule

```rust
// crates/core/src/exact_id.rs
pub const EXACT_ID_CLEANUP_ON_REAL_ROOTS: bool = true;
pub const fn cleanup_enabled(scope: PermitScope) -> bool;
```

One constant. `true`: on real folders, leftovers that the table of section 4 proves can be planned and moved.
`false`: they are still found and shown, and no plan is made and no move is done, because
`scan::exact_place`, which the engine asks before every cleanup plan and again before every move, then names no
place. A sandbox is never affected, so the sample data and every test behave the same with both values. A test
in core checks both values for both kinds of permit.

**It is on, and it stays on.** The author decided that on 2026-12-25, together with the icon and the palette
(`docs/releasing.md`, "Before the first release only"). The limit he decided with is the one of macOS: only
`/Applications`, `~/Applications` and one level below are read, and Launch Services cannot see a copy macOS
never registered (`docs/safety.md`).

### 13.11 Tests

| Where | What | State |
| --- | --- | --- |
| Every build, Linux VM and CI | The pure tests of the seam: command specs, deny lists, the scripted runner, the reasons, the switch, `owner_uid`, the ten gate doc tests | written, run |
| Release test build, Linux VM | `open_real` in a temporary folder, `RealCommandRunner` with harmless `/bin/sh` scripts, the scripted runner refusing a real permit | written, run |
| Every build | The logic of each adapter against scripts and sandbox folders (below) | to write |
| Throwaway container, Linux VM | Real apt and Flatpak with dummy packages | to write |
| Windows VM | Real registry and uninstallers with dummy applications | to write |
| GitHub-hosted macOS runner | A real move to the Trash of a dummy application | to write, cannot run yet |

**Logic tests each adapter must have** (debug builds, any system):

- macOS: a made-up `/Applications` in a sandbox with bundles of every row of the table in 13.5, a binary and an
  XML `Info.plist`, a bundle that is a link, a bundle two levels down (not listed), a damaged `Info.plist`; the
  running check, also with an unreadable list; `PermissionDenied` becomes `Access`; a bundle swapped between
  preflight and uninstall is not moved; no changing call for any blocked row.
- Linux: scripted output of every command for an empty system, a usual one, one with a multi-architecture
  package, one where `flatpak` and `snap` are missing and one where they fail; a simulation that removes a
  second package, one with an `Inst` line, one that differs the second time; the exact arguments of the one
  `pkexec` call; exit codes 0, 100, 126 and 127; a package name that starts with `-`; no `--auto-remove` and no
  `--delete-data` in any call ever made.
- Windows: entries of all three hives with every hidden kind; the same key name in both views; every refused
  form of an uninstall string and at least twenty accepted real-world forms; MSI strings; the wait with the key
  gone at once, late and never; every row of the outcome paragraph; `DirState::Unknown`.

**Real tests.** They are in `crates/adapter-<system>/tests/real_<system>.rs`, behind
`#![cfg(all(not(debug_assertions), target_os = "..."))]`, so only `cargo test --release` on that system builds
them. Each test starts by reading `SPIDERCLEANER_REAL_TESTS`. Unless it is `throwaway-machine`, the test prints
that it did not run and returns. They touch only what they installed themselves.

- **Linux:** a container per run on the Linux VM, named `spidercleaner-real-<distribution>`, from
  `ubuntu:26.04`, `ubuntu:24.04` and `debian:13`, removed with `docker rm -fv` afterwards. The test builds a
  dummy package with `dpkg-deb` (one desktop file, no dependencies), installs it, lists, simulates, uninstalls
  and asks dpkg again. A second dummy depends on the first, to see the refusal. The container has no polkit, so
  `/usr/bin/pkexec` is a two-line script there that runs its arguments: the test proves the exact command, not
  the password dialog. A dummy Flatpak is built from a local repository if that works in a container; if not,
  the report says so. **Not tested this way:** the real polkit dialog. It needs a desktop session.
  **Since 13.19** each container makes a second pass with the real `pkexec` and polkitd.
- **Windows:** on the Windows VM in `C:\work\SpiderCleaner`. The dummy application is a small program the test
  builds, which registers itself under `HKCU` and removes its key and its folder when it is started with its
  uninstall argument. A second one copies itself to the temp folder first, to test the wait. An MSI dummy only
  if one can be built on the VM without new tools. Tests with a window hold `C:\work\_gui.lock`. Defender, UAC,
  the firewall and the accounts are not touched, and no test needs administrator rights.
- **macOS:** the job `real-macos` of `.github/workflows/ci.yml` for `macos-26`: a release test build that makes
  `Example Notes.app` with its `Info.plist` in `~/Applications` of the runner, lists it, moves it to the Trash,
  checks it is gone and is in `~/.Trash`, and removes it there. **It cannot run now:** the repository does not
  exist. Until its first run the move to the Trash is compiled and never executed. Nothing of it may be run on
  the owner's Mac, where a release build with the released identifier passes the gate.

### 13.12 What was checked for this design, and what was not

| Question | How | Answer |
| --- | --- | --- |
| Can the Trash and the list of running applications be reached without `unsafe` in our crates? | Compiled on macOS with `unsafe_code = "forbid"`. Nothing was called. | Yes, with `objc2-foundation` and `objc2-app-kit` 0.3.2 |
| Does `plist` read an `Info.plist`? | One XML document parsed from bytes in memory | Yes, 1.11.0, already in the tree |
| What does `pkexec` answer without polkit? | `debian:13` container, as a normal user | Exit code 127, "Error getting authority" |
| Does a simulation need rights, and what does it print? | The same container | No rights needed. `Remv name [version]`, `Purg` for a purge |
| How much does `--auto-remove` take? | The same container | 520 packages for one calculator |
| Does `dpkg-query -S` take a pattern? | The same container | Yes: `package: /usr/share/applications/x.desktop` |
| Do `cap-std`, `windows-registry` and `win32job` build for Windows without `unsafe` in our code? | `cargo check` for `x86_64-pc-windows-gnu` in a container | See the report of the step |

Not checked: any behaviour on a real Mac or a real Windows. The error number macOS gives for a missing App
Management permission (513) is from Apple's documentation of Cocoa errors, not from a run. The exit codes of
`pkexec` for "dismissed" (126) were from its manual page when this was written. Since 2026-12-25 they are
from real runs too: 13.19. Windows error and exit codes are from Microsoft's documentation.

### 13.13 As built

Read this together with the section of your system. Where it differs from 13.1 to 13.12, this section is right.

#### The gate, condition by condition

| Condition | What proves it |
| --- | --- |
| 1. The bindings to a real system exist only in a release build. A debug build contains the fixture adapter and the logic of the adapters, which can reach nothing real. | Seven `compile_fail` doc tests with a twin that compiles: `spidercleaner_fsops::FsRoot::open_real`, `spidercleaner_platform::system`, `spidercleaner_adapter_macos::real`, `spidercleaner_adapter_linux::real`, `spidercleaner_adapter_windows::real`, `spidercleaner_winsys::start`, `spidercleaner_lib::system_mode`. `platform`: `the_kinds_of_adapter_follow_the_kind_of_build`, `a_debug_build_never_lists_a_system_adapter`. Engine: a debug build refuses an adapter that says `System` (`tests/e2e/refusals.rs`). App: `a_debug_build_has_no_way_to_a_real_adapter` (reads every source file of the app), `a_debug_build_asked_for_the_real_system_opens_nothing`. |
| 2. Every changing function takes a `MutationPermit`, and a permit for real folders exists only in a release build under the released identifier. | `core`: `a_real_roots_permit_needs_a_release_build_with_the_release_identifier`, `a_debug_build_never_gets_a_real_roots_permit`, `a_wrong_identifier_never_gets_a_real_roots_permit`, four `compile_fail` doc tests on the permit. `fsops`: `a_real_root_opens_only_with_a_real_roots_permit` and, in a release test build, the sandbox root that refuses a real permit for every changing call. `platform`: `a_real_runner_needs_a_real_roots_permit`, the scripted runner refuses a real permit. Adapters: `a_permit_that_does_not_fit_the_roots_starts_nothing` (macOS), `a_real_roots_permit_does_not_fit_a_sandbox_adapter` (Linux), `a_permit_for_real_folders_does_not_fit_a_sandbox_root` (Windows). `winsys::start` takes the permit itself and answers `NoPermit` for anything but `RealRoots`: `a_permit_for_a_sandbox_starts_nothing` (release test build, Windows). App: `another_identifier_opens_nothing_and_creates_nothing` (release test build). |
| 3. `BuildSafety::new` stays `pub(crate)`. | The `compile_fail` doc test "A gate that says yes cannot be made by hand" in `crates/core/src/safety.rs`. |
| 4. A test proves that a debug build cannot name a real adapter. | The seven doc tests of condition 1. |
| 5. Tests of the real bindings never run on a developer's computer. | They are behind `#![cfg(all(not(debug_assertions), target_os = ...))]` and return with "NOT RUN" unless `SPIDERCLEANER_REAL_TESTS=throwaway-machine` is set. macOS also asks for `GITHUB_ACTIONS=true`, Linux for the marker file of a prepared container. The app's own real tests (`system_mode/tests.rs`) follow the same rule. Seen: `cargo test --release` without the variable prints "NOT RUN" for each. On the Mac only `cargo clippy` was run for a release profile, and with the development identifier. |
| 6. The updater checks and installs nothing where the gate says no. | `updater/tests.rs`: `where_the_gate_says_no_nothing_is_ever_asked_of_the_backend`, `the_gate_of_this_build_is_the_one_of_the_safety_gate`. |

#### The app's `system` mode

- **Where the code is.** `desktop/src-tauri/src/system_mode.rs`, declared `#[cfg(not(debug_assertions))]` in
  `lib.rs`. It is the only file of the app that asks for a `RealRoots` permit, opens a real root and names a `real`
  module. `debug_deps.rs` (debug builds only) names the same crates with `as _`, so cargo does not call them
  unused: it gives them no name to use. `core_state.rs` decides the mode: `decide_mode(dev_identifier, real_roots,
  platform, can_sandbox)` answers `System(platform)` only when the gate allows real folders.
- **Folders.** The engine's root is the home folder (`~`, the profile folder on Windows). Its data folder is
  `data` in the app's local data folder: `~/Library/Application Support/io.spidercleaner.desktop/data`,
  `~/.local/share/io.spidercleaner.desktop/data`, `%LOCALAPPDATA%\io.spidercleaner.desktop\data`. A data folder
  that is not below the home folder gives `open-failed` and nothing is opened. Display paths start with `~`.
- **The detail of an application is asked for one at a time.** The design put the read-only reasons into the list.
  As built, the list carries the record's blockers (the Status column), and the command `app_detail` asks the
  adapter when a panel opens. Reason: on Linux the answer needs one apt simulation per package, and on macOS
  "running" changes by the minute. The panel offers nothing before the adapter has answered.
- **What the window gets, beyond 12.14.** `EngineStateView::System { platform, readOnly, journalDamaged, homePath,
  report, cleanupAvailable }`. `AppDetailView { key, readOnly, method, location }`. `PlanView.preview` (the
  adapter's `UninstallPreview`, for an uninstall on a real system). `ScanView.unreadable`, `accessGap` and
  `cleanupAvailable`. The error codes `permission-needed` (detail: the permission), `preview-changed`,
  `not-prepared`, `system-failed`. The lists `readOnlyReason`, `uninstallMethod`, `elevation`, `accessGap` in
  `contract/enums.json`.
- **What the window sends, beyond 12.14.** `plan_uninstall` takes `options: { removeSystemSettings }`, one yes or
  no. `open_settings` takes the name of a permission. Rust holds the address and opens it only on macOS.
- **The uninstall dialog** is written from Rust's own copy of the preview, kept by plan ID when the plan was made:
  the way of uninstalling, the names the system gave, the password prompt, and for apt the sentence about system
  settings. A preview of another application is never shown.
- **"Could not be read."** `LeftoverScan.unreadable` names every place of the table that is there and answered
  "permission denied", for the kind of installation the application had. The Leftovers screen names each place
  and never says "No leftovers found" while the list is not empty. On macOS it explains Full Disk Access and has
  "Open Settings". Engine test: `a_place_that_cannot_be_read_is_reported_and_not_called_clean`.
- **"Could not be read", widened.** A place is also named when an entry in it that fits the identifier cannot be
  opened (`blocked: PermissionDenied`), and when the look at the place fails with any error that is not "not
  there" (`scan::place_is_not_there`). Engine tests: `an_entry_that_is_closed_names_its_place_as_not_read`,
  `only_a_place_that_is_not_there_is_passed_over_without_a_word`.
- **A full disk** is its own error code, `disk-full`, from `EngineError::disk_is_full` (the database, the
  journal or a file operation). The journal is written before a move, so a full disk stops a job before the
  move it could not record. A purge gets the room of the reserve file first, an uninstall at its first write
  that finds the disk full (section 7, "As built"), so they still run on a full disk. A start on a full disk gets it too. If the disk was full before
  the reserve could ever be written, the engine cannot open: the error then is a full disk
  (`disk_is_full()`), and the window has no engine: `unavailable` with the reason `disk-full`, which stands
  before `open-failed` in the list of reasons. Both modes ask `sample::open_refusal` for it (also
  `fs_refusal` and `io_refusal`, for the folders that are made before the engine is asked), so a full disk
  or a full quota is named as that and every other error keeps its reason. The window says "The disk is
  full" and that no application was changed and no file was moved away or deleted, and tells the person to free space, quit and open the app again. It
  does not try again by itself. No reset is offered (`canResetSample` is false, `reset_sample_data` answers
  `sample-only`).
  Engine tests in `tests/e2e/review.rs`: the four full-disk tests need `SPIDERCLEANER_TEST_SMALL_ROOT` (a
  volume of a few megabytes; they take turns), the test with folders that cannot be written runs everywhere.
  The fourth, `an_uninstall_on_a_full_disk_is_honest_and_leaves_everything_whole`, runs five uninstalls:
  planned with room, planned on the full disk, without the reserve, and with a disk that fills up while the
  uninstaller runs, with and without the reserve. Each must end as completed with the removal on record, or
  answer "disk full". Afterwards the items of the recovery folder are the same, the index says what the
  journal says, no job is open, and a start with room finds nothing to put right.
  App tests: `a_full_disk_is_named_and_nothing_else_is_called_one`,
  `a_full_disk_at_the_start_is_its_own_reason_and_offers_no_reset`, and two starts on a really full volume
  named `a_start_on_a_full_disk_says_that_the_disk_is_full`: one in `sample.rs` (needs the small volume) and
  one in `system_mode/tests.rs` (release only; needs the small volume and the real tests switched on).
- **Where cleanup is off.** Wherever `EXACT_ID_CLEANUP_ON_REAL_ROOTS` is `false`. Then `cleanupAvailable` is
  false, no candidate is selectable, the button is disabled with a sentence, and `plan_cleanup` refuses. The
  switch is the same on all three systems: Windows is no exception any more (13.15).
- **Known limits of the app layer.** The names for a dialog or a list are read with a new inventory each time.
  (On macOS that no longer starts `pkgutil` for a bundle that was answered before: 13.5.) A job that did not end in a verified removal is
  named by the identifier in History when the application is gone from the list. `WouldRemoveOthers` shows in the
  list only after the panel of that package was opened once.

#### macOS, as built

- `MacRoots` has a fourth field, `user_applications_unreadable`: "missing" (the list is whole) and "there but not
  openable" (incomplete) are different answers.
- `TrashError::TrashedOther { trash_path }`: the move happened and the object in the Trash is not the checked one
  (the known gap of 13.5). The answer is a failed uninstall that names the Trash address. `IdentityChanged` means
  only "nothing was moved" and becomes `PreviewChanged`.
- An uninstall needs a check from `preflight` or `prepare_uninstall` that is not older than the plan's lifetime:
  the identity of the bundle is kept per key, used once, and a bundle that was swapped since is not moved.
- The same identifier twice in one scope marks every copy `Duplicate`. Copies with exactly the same key are one
  row. The same identifier in `/Applications` and `~/Applications` are two keys and both are offered.
- A readable `Info.plist` that is damaged or has no usable identifier is not listed and does not make the list
  incomplete: one broken bundle would otherwise switch cleanup off for good. "Could not be read" does.
- A Caskroom that is there and cannot be read makes the list incomplete. Casks are found by the names of the
  `.app` folders in `Caskroom/<cask>/<version>/`. No `brew` is started.
- `access_gaps` reports only App Management. The same system error also comes for a bundle that is locked in
  Finder, for a folder the user may not change and for a read-only volume. The logic cannot tell these apart
  through its roots (no mode bits, no file flags), so the window's text says "macOS refused the move", names
  App Management as the usual reason and the others after it.
- **A bundle that holds a system extension is listed only** (`ReadOnlyReason::SystemExtension`): anything at
  `Contents/Library/SystemExtensions` that is not plainly "nothing" counts, like the App Store receipt. A rule
  of form, for every vendor. The vendor list in `deny.rs` stays as the second barrier. A privileged helper
  (`Contents/Library/LaunchServices`) is not a reason: nearly every larger application has one, and the Trash
  is how macOS removes those too. What such a helper left in `/Library` stays there.
- **Copies the list does not read.** `MacSystem::bundles_with_identifier` asks Launch Services
  (`NSWorkspace.URLsForApplicationsWithBundleIdentifier`) and leaves out paths that are no longer there.
  `PlatformAdapter::known_elsewhere` answers yes when any of them is not in a Trash (`.Trash`, `.Trashes`).
  The engine asks it in the leftover scan and again in `why_not_clean` before every move. Yes and every error
  give the `OtherOwner` contradiction: all leftovers shown, none selectable. **The system's question has no
  error:** it answers an empty list when no application matches. So the binding asks Launch Services in the
  same call for Finder (`queries::CONTROL_IDENTIFIER`, `com.apple.finder`). If that list is empty, the answer
  is `QueryError::Failed` (`queries::register_answer`), which counts as "another copy". That a register which
  cannot be asked answers with an empty list is an assumption. Apple's documentation does not say it, and no
  run has shown it. Limits: Launch Services knows a
  bundle only once Finder, the Dock, Spotlight or `open` has seen it, and the question is by the exact
  identifier, so an unlisted application whose identifier only starts with the removed one is not found.
- `is_bundle_place` refuses a bundle inside a bundle (`Notes.app/Inner.app`).
- **The running check sees the user's own session only.** `NSWorkspace` does not list a bundle that runs in
  another user's session (fast user switching), nor a background program that launchd started from inside a
  bundle. Such a bundle is moved while it runs.
- Not recognised: a package-installed application that was moved after installing, and iOS applications on a Mac.
- **Since 2026-12-25 the binding has run on a hosted runner: 13.24.** What follows is the state before
  that. **Never executed:** the whole binding (`real.rs`): the Trash call, the list of running applications, the
  question to Launch Services, the real `pkgutil`. It was compiled by clippy on the Mac in a release profile.
  Error numbers (Cocoa 513 and 257, POSIX 1 and 13) are from documentation. The output form of
  `pkgutil --file-info` (the lines `volume:` and `path:`, exit 0, also for a path that does not exist) was
  seen on a Mac on 2026-12-25 with the tool alone, on a scratch folder: one call took 0.02 to 0.09 seconds
  with 51 receipts. The binding's own call of it was not run. The job `real-macos` runs the binding on a
  hosted runner once the repository exists: the list (the test prints the time of the first and of the
  second reading), the move to the Trash, the refusals (App Store receipt, Apple identifier, root-owned,
  system extension), a dummy application that is started and refused while it runs
  (`tests/real_macos_running.rs`, a program of its own), a second copy registered with `lsregister`, and a
  dummy cask if the runner has a Caskroom. The second-copy test builds two whole dummy bundles with a
  compiled program (`tests/support/mod.rs`), waits up to 20 seconds for the register, and prints
  "NOT CHECKED" on a runner without a compiler. If a runner does not have Finder registered, that test fails
  with an error in its printed line, which would itself be a finding.
- **What a hosted runner cannot show**, and what stays for a test by hand on a Mac in daily use: the refusal
  for a missing App Management permission (the dummies are unsigned and made by the same user), Full Disk
  Access and the system's own question in front of `~/Library/Containers`, and what Finder offers for a
  trashed bundle.

#### Linux, as built

- `ToolPaths` has no `apt_mark`. `LinuxPorts.user_env` gives `flatpak` and `snap` the variables `HOME`,
  `XDG_DATA_HOME`, `XDG_RUNTIME_DIR` and `DBUS_SESSION_BUS_ADDRESS`. `pkexec` gets none of them.
- **apt answers, dpkg acts.** The simulation is
  `apt-get -s -o APT::Get::AutomaticRemove=false [-o APT::Get::Purge=false] remove|purge <package>` (the second
  option only for a plain remove). The one changing command is
  `/usr/bin/pkexec /usr/bin/dpkg --remove|--purge <package>`. Why not apt for the run: the second simulation
  comes before the password prompt, and the prompt can stay open for any length of time. A package that
  depends on the target and is installed in that time made `apt-get -y remove` take both (seen on all three
  systems by the reviewer). `dpkg --remove` refuses instead and changes nothing. dpkg also reads no `+` or `-`
  at the end of a name, and no apt setting can turn its remove into a purge. A refused removal leaves the
  package in the state `ri` (removal wanted, installed), or `pi` after a refused purge. The result of the
  failed uninstall says so, right after its first sentence (`REMOVAL_NOTED`): "The package is still
  installed. dpkg keeps a note that its removal was asked for ... The note removes nothing by itself." A real
  run on all three systems showed that `apt-get -s upgrade`, `dist-upgrade` and `autoremove` name no removal
  for such a package.
- **flatpak runs in `C.UTF-8`**, every other tool in `C` (13.6). A test that runs after every logic test asks
  for exactly that.
- **After the run the whole list is compared** with the one read before the prompt. If any other package went
  away in that time, the answer is `Failed` with their names and "Not verified": the command that ran cannot
  have taken them, so another program did.
- **A package counts as on the system by the second letter of its status** (`n` and `c`: not installed, every
  other letter: there), so `hi` (on hold) and `ri` are listed. A package on hold is read-only
  (`ReadOnlyReason::HeldPackage`).
- **apt's own warnings are read from the simulation**: "essential packages will be removed" (it also covers
  `Important: yes`, which no field of dpkg-query shows) gives `EssentialPackage`, "held packages will be
  changed" gives `HeldPackage`. Without this dpkg would remove an `Important: yes` package, which it does not
  know as protected.
- **A simulation is not relied on** when apt printed an `E:` line or `W: Unable to read ...` as an error: the
  simulation runs without rights and may not have seen a settings file that only root can read. The answer is
  a `Query` error, and nothing is offered.
- Flatpak needs a preview too. It holds `id/arch/branch`. A changed branch gives `PreviewChanged`. For Flatpak
  the preview always says `removeSystemSettings: false`: there is nothing to purge.
- No `pkexec` on the system: a failed uninstall with the sentence "Nothing was changed", not an error.
- `Hidden=true` counts like `NoDisplay=true`. A desktop file that is a link is not followed and does not count.
  `snap list` also gets `--unicode=never`.
- When `flatpak` or `snap` is installed and fails (snapd stopped or masked), the whole list is incomplete, and
  then no removal is called verified, also not of a Debian package that dpkg confirms as gone. That is kept on
  purpose: the check for another owner of a leftover needs every source. The window says that a part of the
  system could not be read, without naming the part. Scripted test:
  `a_snap_tool_that_fails_keeps_a_removed_package_from_being_called_verified`.
- **What `pkexec` ends with** (real runs with polkit 124, 126 and 127: 13.19). 126 is a pressed Cancel and
  nothing else: `Cancelled`. A refusal by a rule, a wrong password in a terminal prompt and a closed terminal
  prompt all end with 127 and "Not authorized". A session without an agent ends with 127 and "Error creating
  textual authentication agent". The older note here, that polkit also uses 126 for "not allowed", was wrong
  in every run. For 127 the message is one of three sentences, chosen by pkexec's words (`pkexec_refusal`,
  test `what_pkexec_says_with_127_decides_the_sentence`).
- **After 126 or 127 dpkg is asked again** (`pkexec_ended`). Both codes are pkexec's own and say that dpkg
  was not started. But the prompt can stay open for any length of time, so "nothing was changed" is not
  taken on trust: the adapter asks the package's state once more through the same port as after a normal run
  (`dpkg-query -W -f '${db:Status-Abbrev}\t${Version}\n' <package>`) and compares it with the list read at
  the start of the uninstall (`Reading.states`, one `PackageState` per installed package). **"As it was"
  means the three status letters and the version, letter for letter**: what is wanted, what is there, the
  error mark, and the version as dpkg wrote it. So a package that was already `ri` and still is counts as
  unchanged, and a hold that was set, a removal note that came or went, a half-done state (`iU`, `iF`,
  `iH`), the mark "reinstall required" and another version all count as a change. The files of the package
  are not looked at. Unchanged: 126 is `Cancelled`, 127 is `Failed` with "Nothing was changed.". Not
  installed any more: `Failed` with "But the package is not installed any more. SpiderCleaner did not see
  dpkg run: another program may have removed it. Not verified." Still installed and anything differs:
  `Failed` with "dpkg's record of the package changed meanwhile", in brackets what differs (the state now
  and before, the version now and before), plus the note's text when it is now `ri` or `pi`. An answer
  without both fields, or an installed package without a version, is not readable. State not readable: `Failed` with "The system could not be asked whether the
  package is unchanged", also for 126. So a closed prompt is a cancel only when dpkg confirms it. The
  adapter never answers `Succeeded` here: the engine's new list decides, as after every uninstall. Still one
  `pkexec` call for one package. Scripted tests in `tests/logic.rs` for each case and both codes. **Seen
  with scripted tools only:** in every real run the package was as it was.
- **polkit.** `pkexec` works without a file of ours: polkit's own rule asks an administrator for the password and
  names `/usr/bin/dpkg`. `crates/adapter-linux/polkit/io.spidercleaner.desktop.policy` only changes the
  wording of the prompt, and polkit matches it by program path, so it applies to every `pkexec dpkg` on a
  computer where it is installed. The Debian package installs it (13.15). An AppImage cannot. The crate's
  README has the whole reasoning.
- **A terminal without an agent.** `pkexec` asks for the password in the terminal it was started from when the
  session has no polkit agent. The runner does not detach from the terminal, so SpiderCleaner started from
  such a terminal would wait there. Known from how `pkexec` behaved in the test containers, not from a run of
  the app.
- **The deny list names the session packages of the common desktops** (`deny.rs`): GNOME, KDE Plasma, Xfce,
  Cinnamon, MATE, LXQt, LXDE and openbox, Budgie, Unity, UKUI, the flavour metapackages of Ubuntu, Debian's
  desktop tasks, the login screens and the display servers. Every name was looked up with `apt-cache policy`
  on the three systems. Tests: `the_session_of_every_common_desktop_is_denied` and
  `the_applications_of_those_desktops_are_not_denied`. Not named: sway, labwc, enlightenment, lomiri, cosmic.
- **Snaps against real output.** `parse.rs` holds the output of `snap list --color=never --unicode=never` of
  snap 2.78, recorded byte for byte on Ubuntu 24.04.5 and 26.04.1 (11 snaps from the store, one disabled,
  one in devmode, one classic, one installed from a file, one on a long branch, and the answer of a system
  with snapd and no snap). The parser read all of it as written (`the_real_answers_of_snap_are_read`). The
  adapter itself has never run against a live snapd: the containers of the real tests have none. A desktop's
  own snaps (Firefox, the app store) were not recorded.

#### Windows, as built

```rust
pub trait WinSystem: Send + Sync {
    fn uninstall_entries(&self) -> Result<Vec<RawEntry>, QueryError>;
    fn entry_exists(&self, key: &EntryKey) -> Result<bool, QueryError>;
    fn msix_packages(&self) -> Result<Vec<MsixPackage>, QueryError>;
    fn dir_state(&self, path: &str) -> DirState;
    /// Returns at once. The logic watches the registry while the uninstaller runs.
    fn launch(&self, permit: &MutationPermit, launch: &Launch, may_ask_for_rights: bool, cancel: &CancelToken)
        -> Result<Box<dyn RunningUninstall>, LaunchError>;
    fn is_elevated(&self) -> Result<bool, QueryError>;       // an error counts as yes
    fn msi_instances(&self, product_code: &str) -> Result<Vec<MsiInstance>, QueryError>;   // 13.18: wording and offer only
    fn sleep_ms(&self, ms: u64);
}
pub trait RunningUninstall: Send { fn poll(&mut self) -> RunState; }   // Running | Ended { exit_code, saw_everything }
pub struct WaitLimits { pub poll_ms: u64, pub limit_ms: u64, pub settle_ms: u64, pub handoff_ms: u64 }
                                                             // STANDARD: 500 ms, 30 min, 15 s, 3 min
```

- `launch` returns a handle instead of an end, so an uninstaller that keeps a last window open does not hold
  the job for 30 minutes after its entry is gone. `RunEnd` is gone.
- **A per-user entry never gets the UAC retry.** `may_ask_for_rights` is true only for machine entries. An
  `HKCU` entry whose uninstaller needs administrator rights fails with "Nothing was started". "Machine entry"
  and "per-user entry" mean the place of the entry here and in the next point, never for whom a product is
  installed (13.18).
- **While SpiderCleaner itself is elevated, no entry of the current user is run**
  (`ReadOnlyReason::ElevatedProcess`). A started program gets the rights of the process that starts it, and an
  `HKCU` entry is text that any program of the user can write. `winsys::is_elevated` reads the token
  (`TokenElevation`). "Windows would not say" counts as elevated. With UAC switched off an administrator's
  programs are always elevated, so such a user gets no uninstall of per-user entries at all.
- **An MSI product is removed only by the product code of its own entry.** An entry that is no MSI product and
  whose string names a product code (`MsiExec.exe /X{code}`) is listed only: its name, publisher, scope and the
  deny list would all be checked against the wrong thing. This also takes away the common wrapper entry in
  front of a hidden MSI. An `HKCU` entry named like a product code with `WindowsInstaller = 1` is listed only
  when either view of `HKLM` has a key of that name (hidden ones count): Windows Installer would remove the
  product for all users and ask for rights by itself. Limit: this trusts that every product for all users has
  its key in `HKLM`, which is what Windows Installer writes.
- **Only what was shown is started.** `prepare_uninstall` keeps the `Launch` per application and puts it into
  the preview as one line (`UninstallPreview::command`), which the native dialog shows. `native_uninstall`
  answers `NotPrepared` without one (or after the lifetime of a plan) and `PreviewChanged` when the registry
  names another command by then. Each answer is used once.
- A cancel during the wait ends the wait and never stops the uninstaller. The answer is "not verified".
- **Work that was handed on.** When the uninstaller and everything it started ended without an error and the
  entry is still there, the registry is watched for `handoff_ms` more (3 minutes), because an uninstaller can
  pass the work to a program that was already running (a launcher, a service, the Task Scheduler), which the
  job does not see. Then: "still in the list. It may have been cancelled, or it handed the work to another
  program. Look again later." An exit code that is not zero keeps the short wait.
- Stricter than 13.7: any `%`, tab or control character refuses the string. 72 program names and every name
  that starts with `python` are refused, and every program below a top folder named `Windows`, on any drive.
  `..`, wildcards, colons, device names and a trailing dot or space are refused. The name list is best effort:
  a copy of an interpreter under another name passes it. The binding refuses a program on a drive letter that
  stands for a network share (`winsys::drive_is_remote`, `LaunchError::NetworkDrive`).
- An entry without `InstallLocation` is `Succeeded` when its key is gone: only the entry was checked. Exit codes
  3010 and 1641 are `NeedsRestart` whether the key is gone or not.
- The deny list has more makers and names of security products and guest tools, and compares without regard to
  doubled spaces. It is still a list. Asking Windows Security Center for the registered products is not built.
- The same product code in both `HKLM` views is one record, read-only `Duplicate`. A registry that cannot be read
  gives an empty, incomplete list and `Query` errors, never "not found".
- **MSIX is not listed.** `msix_packages` answers `NotPresent`. The Applications screen says so.
- **winsys** is the one crate with `unsafe`: `CreateProcessW` suspended, a new Job Object, resume, and on error
  740 one more start through `ShellExecuteExW` with "open", never "runas". `start` takes `&MutationPermit` and
  refuses any that is not `RealRoots`, so the crate depends on `spidercleaner-core` and on nothing else of
  ours. It also has `is_elevated` and `drive_is_remote`, which only read. Its whole `sys` module is
  `#[cfg(all(windows, not(debug_assertions)))]`: a debug build on Windows has no function that starts a program.
  No `win32job`: the process must be in the job before it runs.
- **fsops on Windows** opens roots by handle without following links. The marker file of a private folder is
  known by its identity, not by its name: another letter case, the short name (`SPIDER~1`) and a hard link are
  all refused by `remove_file` and `remove_tree`. The move and the purge are built: section 13.14. Only
  `owner_uid` answers `Unsupported`.
- Known limit: arguments are split and written again by the standard Windows rules. An uninstaller with its own
  command-line reading can see other quoting than its entry wrote.
- **Never executed:** the UAC path (error 740, the retry, 1223), an entry of the 32-bit
  view made by a test, a program on a network drive. (An MSI product was, later: 13.18.)

#### What ran where (2026-12-25, after the review fixes)

| Where | What | Result |
| --- | --- | --- |
| Linux VM, container | `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`, `cargo test --workspace`, debug | clean, 698 tests and 21 doc tests passed. The full-disk test ran on a volume of 6 MB (the engine answered "the disk is full", 8 of 8 leftovers in place). The container works as root, so the two tests about folders without permission printed "not checked" there. |
| Linux VM, container | The crates with release-only code as a release build: clippy and tests | clean, 572 tests and 21 doc tests passed. The real tests printed "NOT RUN", as they must there. |
| Linux VM, container | The web UI: type check, 147 tests, build, `npm audit --omit=dev`. actionlint and shellcheck. | passed, 0 advisories |
| Linux VM, throwaway containers | `crates/adapter-linux/tests/real/run.sh`: the adapter against real dpkg, apt and Flatpak, Ubuntu 26.04, Ubuntu 24.04, Debian 13. New in this run: a package on hold, a package marked `Important: yes`, a settings file of apt that only root can read, and a package installed by the stand-in for `pkexec` right before the command starts | passed on all three. In the last case dpkg ended with code 1, both packages stayed, and the target was left in the state `ri`. |
| Linux VM, throwaway container (Ubuntu 24.04) | `scripts/real-linux-app.sh`: the app layer lists the container, refuses the read-only dummies, uninstalls a dummy package (purge) and a dummy Flatpak, moves the Flatpak's data folder to the recovery folder and puts it back | passed (5 tests) |
| The same container, `GUI=1` | The released app on a virtual display: list, panel with the real simulation, native confirmation, uninstall through the stand-in for `pkexec`, "Verified removed" | passed, driven by mouse clicks. The command that reached the stand-in: `/usr/bin/dpkg --remove spidercleaner-dummy-paint`. Pictures in `screenshots/linux/`. |
| Windows VM, fresh copy of the sources | The web UI: type check, tests (146 passed, 1 skipped), build. clippy and tests of the workspace (debug, 399 tests). clippy and tests of the crates with release-only code as a release build (372 tests) with the real tests | passed |
| Windows VM, SSH session (elevated) | The real tests: 13 of the adapter with dummy applications registered for the machine (64-bit view) and one real NSIS uninstaller, 13 of winsys. An entry of the current user was refused (`ElevatedProcess`), nothing was started for it. The marker file was refused as `.SPIDERCLEANER-RECOVERY` and as `SPIDER~1`. | passed. The machine's list: 20 applications, 8 offered. |
| Windows VM, desktop session (not elevated, through the GUI helper) | The same 13 tests of the adapter, with the dummies registered for the current user | passed. 20 applications, 10 offered. |
| Windows VM, desktop session | The released app's window | **not driven again after the fixes** (it was after the review of 13.16, see there). The run before the fixes was in `screenshots/windows/`. The confirmation now also shows the command that is started: that text was tested in Rust, not seen in the window. |
| Mac | `cargo clippy` for the workspace (debug) and for the crates without the app in a release profile. The pure tests of the crates in temporary folders (590), as a normal user: there the two tests about folders without permission really ran. | clean, passed. Nothing of the binding was run. |
| GitHub-hosted runners | The jobs `real-macos`, `real-linux`, `real-linux-app`, `real-windows` and the release tests on three systems | **not run: the repository does not exist** |

What no machine has shown: a real move to the Trash on macOS, the question to Launch Services, the list of
running applications, a refusal for App Management or Full Disk Access, the polkit password dialog of a
desktop, a UAC prompt, the adapter on a system that has snaps, and an update from a published release. (An
MSI uninstall ran later: 13.18. The real `pkexec` with polkitd, and an update between two trial builds, ran
later too: 13.19 and 13.16.)

### 13.14 Windows: the move, the purge and the leftover places, as built

#### File operations

`spidercleaner_winsys::fs` is compiled into every build for Windows, debug builds too, because the test sandbox
moves files. **No function in it takes a path.** Each takes the handle of an opened folder and one name, and the
name can hold no separator, no drive, no stream (`:`) and no `..`. So it cannot reach a place its caller could not
reach already, and a debug build still has no way to a real folder: `FsRoot::open_real` is release-only, and so is
the start of a program.

| Function | The call to Windows | What it gives |
| --- | --- | --- |
| `open_dir_at(parent, name, share_delete)` | `NtCreateFile` with `RootDirectory = parent`, `FILE_OPEN`, `FILE_DIRECTORY_FILE`, `FILE_OPEN_REPARSE_POINT` | One folder below an opened folder, opened as itself. A link or a junction is opened as the link, and the caller refuses it. |
| `open_for_change_at(parent, name)` | the same, with `DELETE` access and no sharing of delete | One object, whatever it is, with the right to rename or delete it. Nobody else can rename or delete it while the handle is open. |
| `info(handle)` | `GetFileInformationByHandle`, `GetFileInformationByHandleEx(FileAttributeTagInfo)` | Volume serial number, file index, attributes, reparse tag, link count. |
| `rename_no_replace(permit, object, to_dir, name)` | `NtSetInformationFile(FileRenameInformation)` with `ReplaceIfExists = FALSE` and `RootDirectory = to_dir` | One rename by handle that fails with "already exists" when the name is taken. |
| `delete(permit, object)` | `SetFileInformationByHandle(FileDispositionInfoEx)` with `DELETE`, `POSIX_SEMANTICS`, `IGNORE_READONLY_ATTRIBUTE` | Removes one opened object. A folder must be empty. |
| `open_file_for_write_check_at(parent, name)` | `NtCreateFile` with `FILE_WRITE_DATA`, `FILE_NON_DIRECTORY_FILE`, everything shared | The question "is a program running from this file". Nothing is written. A file that is mapped as a running program, or held by a program that does not share writing, answers sharing violation (32). |
| `open_file_for_read_at(parent, name)` | the same with read access | The first bytes of a file that cannot be asked by a write open. |
| `open_for_look_at(parent, name)` | the same with `FILE_READ_ATTRIBUTES` only | A handle to ask `info`, for an object that is a folder, a link or a file. |

**How the rename was chosen.** From Microsoft's pages for `FILE_RENAME_INFO` and `FILE_RENAME_INFORMATION`, read on
2026-12-25. `ReplaceIfExists = FALSE`: "the rename operation should fail if a file with the given name already
exists". The form with a folder handle: "A relative file name. In this case, the RootDirectory member contains a
handle to the target directory for the rename operation. The file name itself must be a simple file name." "A
file or directory can only be renamed within a volume", so nothing is ever copied. "A directory cannot be renamed
if it or any of its subdirectories contains a file that has open handles." The Win32 function
`SetFileInformationByHandle(FileRenameInfo)` is the same operation and its page allows a `RootDirectory` too, but
on the test machine (Windows 11) it answered `ERROR_INVALID_PARAMETER` for every call with a folder handle and a
simple name. So the native call is used. The Win32 form without a folder handle needs a full path, and nothing
here takes one. `FileRenameInformationEx` only adds flags about replacing and about storage reserves.

**What fsops does with them** (`crates/fsops/src/windows.rs`, no `unsafe`):

- **A folder on the way** is checked by name, opened by `open_dir_at`, and then the handle is asked. A reparse
  point of any kind is `SymlinkInPath`. Another identity than the check saw is `IdentityChanged`. The handle is
  held without sharing of delete, so the folder and every folder above it cannot be renamed or deleted while it
  is open. That is what `cap-std` asks of a folder handle it is given.
- **`rename_noreplace`** opens the source by `open_for_change_at`, asks the handle for its identity, and renames
  that handle. So the object that moves is the object that was checked. On macOS and Linux the source is named,
  not held, and a foreign object that was moved is put back (`rename_back`). On Windows that case cannot happen:
  a foreign object under the name gives `IdentityChanged` and nothing has moved. The check "one path lies in the
  other" compares the text without letter case and then the identities of the folders, so a short name
  (`LONGFO~1`) is seen.
- **`remove_tree`** opens every object by `open_for_change_at`, holds it, empties it if it is a real folder
  (through a second handle that shares delete, for the listing), and removes it by its handle. A link or a
  junction is removed as itself. A folder that a volume is mounted in stops the removal (`CrossVolume`,
  13.20). The marker file is refused under every spelling, by identity.
- **A running program is asked for before a move and before a purge** (`check_not_in_use`). Windows refuses a
  rename only for open handles. A running `.exe` or a loaded `.dll` is mapped as an image and holds no handle,
  so Windows moves the folder under it without a word, and a later purge would remove the data files and stop
  at the program (seen on the test machine on 2026-12-25 with a running copy of `ping.exe`). So every file of
  the tree is opened once for writing, with everything shared, and closed again: sharing violation is `InUse`,
  and nothing has changed. A file that cannot be opened for writing at all (the read-only attribute, or no
  right to write) answers "access denied" whether a program runs from it or not. Such a file counts as free
  only when it cannot be a program: it does not start with `MZ`. One that does is `InUse` too. A purge asks
  first (`PrivateDir::check_not_in_use`, called by the recovery crate before it writes down its intent), so an
  item is removed as a whole or not at all. **Not closed:** a program that is started between this check and
  the rename. The check cannot be held open, because Windows does not rename a folder while a file in it has
  an open handle.
- **Which calls go by handle and which by the path of a handle.** By handle and one name, through winsys: the
  open of every folder on the way, the open of the object that moves, the rename, the open and the delete of a
  purge, and the in-use question. Through `cap-std`: the status of a name, the listing of a folder, and the
  open, the creation and the removal of our own files. On Windows `cap-std` 4.0.3 asks the folder's handle for
  its full path, joins the name and opens that text. That is safe here because every folder on the way is held
  open without the right for others to rename or delete it. It has two consequences that the code now says
  out loud. A root that is not on a local drive is refused when it is opened (`FsError::NotLocal`, shown in the
  window as "your home folder is on a network drive"): for a network path the joined text is no path, and a
  listing answered "not found" for a folder that was there. And a name from a listing that Windows reads
  differently from how it is written (a dot or a space at the end, a device name) makes the whole folder
  `FsError::UnsupportedName`: the scan shows such a leftover as one that cannot be chosen, never as absent.
- **Errors.** Sharing violation (32, another program holds the object) and access denied (5, a folder with an
  open file in it) are `PermissionDenied` when they come from the rename itself, and nothing has moved.
  `ERROR_ALREADY_EXISTS` is `AlreadyExists`, also for a name that differs only in letter case.
  `ERROR_NOT_SAME_DEVICE` is `CrossVolume`. `InUse` and `UnsupportedName` reach the window as the skip reasons
  `in-use` and `unsupported`.
- **Not done.** A folder cannot be flushed to the disk through these handles. NTFS keeps a rename whole in its
  own journal, and the recovery journal is written for "moved" and for "not moved". A purge does not change
  access lists: a folder its owner may not open stays, with `PermissionDenied`. File identity is the 64-bit file
  index: a ReFS volume with 128-bit numbers was not looked at.

#### Leftover places

Windows has no identifier that names folders. So the adapter writes down, right before it starts an uninstaller,
what the entry says about itself: `InstallLocation`, the name and the publisher. The record lives in memory, like
the proof of a removal. After a verified removal the engine asks for it (`PlatformAdapter::recorded_traces`): for
the scan, again before a cleanup plan, and again before every move (`scan::exact_place`).

**"Verified removed" on Windows means: the entry is gone from the registry.** The folder the entry named gets the
settle time to go away. If it still holds something after that, the uninstall is not called failed any more: the
folder is what the application left behind.

**(a) The install folder** is a candidate that can be chosen only when all of this holds:

1. The entry named it as `InstallLocation` when its uninstaller was started, as a full path on a drive without a
   variable, `.` or `..` (`command::look_path`).
2. It lies below `AppData\Local\Programs` of the user's profile and is not that folder itself. So it is never a
   drive, the folder of Windows, the profile or a folder for all users.
3. The entry's own uninstaller, the program that was started, lay inside that folder. An entry of the current
   user is text that any program of that user can write, and `InstallLocation` alone could name the folder of
   something else. An entry whose uninstaller lies elsewhere, and an MSI product (it names no program of its
   own), keep their folder shown and not selectable.
4. No entry that is installed now, hidden ones included, has anything to do with the folder
   (`another_entry_claims`). Three things count. (i) Its `InstallLocation` is the folder, one inside it or one
   around it. (ii) A file it names lies in the folder: the program of its `UninstallString`, and the files of
   `DisplayIcon`, `QuietUninstallString` and `ModifyPath` (`command::named_file`, which refuses nothing because
   nothing is started from it). (iii) Any of those values holds the end of the folder's path as text
   (`\programs\vendor\app` followed by a backslash, a quote, a comma or the end), which also finds a path
   behind a variable or inside an argument. (i) and (ii) are compared by the text without letter case and by
   what the folders are on the disk (`WinSystem::folder_chain`): the volume serial number and file index of
   the nearest folder on the path that is there and of every folder above it, after links, junctions and short
   names are resolved. That look reads only and, unlike everything that changes something, it follows links:
   a short name of the profile folder (`C:\Users\LONGUS~1`) and a junction outside the profile
   (`C:\Documents and Settings` leads to `C:\Users` on every Windows) are the same folder under another text.
   An `InstallLocation` that cannot be read as a path, a folder that cannot be read or lies on a network
   drive, and a registry that cannot be read all count as "another one does".
5. No installed entry has a key name that starts with the removed one (the rule of the other systems).
6. It is a real folder reached from the profile by handle, one name at a time, with no reparse point on the way
   or as the folder itself, on the volume of the recovery folder, with no hard-linked file in it and no name
   Windows reads differently.

Then it is `VerifiedAppData`: it can be chosen, and it is never chosen for the user. If 3, 4 or 5 fails it is
shown as `Protected`. Why rule 4 looks at more than `InstallLocation`: on the test machine 102 entries had an
uninstall string and 10 of them an `InstallLocation`. A folder anywhere else that still holds something is only told to the person, with the reason
(`Engine::remains_outside`): `needs-administrator` below the folders for all users (their names come from
`HKLM\Software\Microsoft\Windows\CurrentVersion`, not from the environment), `other-location` elsewhere. Such a
folder has no candidate, no plan and no move. SpiderCleaner never asks for administrator rights. The profile, a
folder around it, a folder directly on a drive and the folders for all users themselves are never named at all.

**(b) A folder named like the application or its publisher**, directly in `AppData\Roaming` or `AppData\Local`,
compared without letter case, is shown as `Uncertain` and can never be chosen: `NameForm::AppOrPublisher` gives
`Supporting` at most, `Candidate::selectable` refuses such a row whatever the candidate says, and `exact_place`
never answers it. Names of fewer than three characters and a few names every Windows has are not looked for.

Nothing else is looked at.

**Known limits.** An application that names no `InstallLocation`, one whose uninstaller lies outside its folder
and an MSI product have no install folder that can be chosen. Another installed program that keeps files in the
same folder is not seen by rule 4 when its entry names no path at all (an MSI product without `InstallLocation`
and without an icon) or names only files in another place (an installer that keeps its uninstaller in a package
cache). Rule 3 is what stands in front of that case: the removed entry must have had its own uninstaller in the
folder. A folder that passes goes to the recovery folder, from where it can be put back. After a restart of SpiderCleaner there is no
record, so nothing of an earlier uninstall can be chosen. `AppData` that was moved to another place by the system
is a link or is missing below the profile, and is then not looked at.

**The fixture** has the same tables. A made-up program of Windows with leftovers has an uninstaller that takes its
program files and leaves its folder, and the fixture adapter keeps the same kind of record. So the sample system
of a development build has Windows leftovers of all three kinds.

**The app layer** shows all of this since the integration step: see 13.15.

#### Tests

| Where | What | Result |
| --- | --- | --- |
| Windows VM, debug | `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`, `cargo test --workspace` | clean, 615 tests passed (before this step: 399). Of them fsops 58, winsys 11, recovery 88, platform 22 + 33 + 1, engine 3 + 56, adapter-windows 63. |
| Windows VM, release, SSH session (elevated) | clippy and tests of core, fsops, platform, recovery, engine, adapter-windows and winsys as a release build, with the real tests switched on | clean, 480 tests passed: fsops 61, winsys 19, recovery 88, engine 3 + 55, platform 22 + 34 + 1, adapter-windows 64 + 13 real + 1 real cleanup. The app crate was not built as a release build here. |
| Windows VM, SSH session (elevated) | `tests/real_windows_cleanup.rs`: a dummy in the real `AppData\Local\Programs` of the test user, entry for the machine, uninstalled by its own uninstaller through the real adapter and the engine, verified, shown, moved (4135 bytes in 4 files, one read-only), restored, moved again, purged. A folder in `AppData\Roaming` named like the dummy was shown as uncertain and stayed. | passed |
| Windows VM, desktop session (not elevated, through the GUI helper, no window) | The same test with the entry for the current user, and the 13 real tests of the adapter | passed |
| Linux VM, container | `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`, `cargo test --workspace`, debug | clean, 732 tests passed |
| Linux VM, container | clippy and tests of core, fsops, platform, recovery, engine, the three adapters and winsys as a release build | clean, 564 tests passed. The real tests printed "NOT RUN", as they must there. |

Tested on Windows in fsops and winsys: a junction and a symbolic link on the way and as the object, a name clash,
a clash in letter case only, a short name, paths of more than 480 characters, read-only files, another stream of
a file kept by the move, a file held open by another process (a typed error and nothing moves, not even a part
of a folder), a held folder that cannot be swapped, the source swapped or taken away between the check and the
move, and the purge with links, read-only files and a held file. The crash tests of the recovery folder and of
the engine run there too, with a process that is really ended at every failpoint.

**A second volume** was not tested when this section was written. It was on 2026-12-25, with a virtual disk
that is attached for the run and detached afterwards (`scripts/second-volume-windows.ps1`), and the run
changed the code: see 13.20.

### 13.15 Windows in the app layer, and the state before the first push

What the app layer (`desktop/`) does with 13.14. Where this section differs from an older one, this one is right.

- **Cleanup is available on Windows.** `AppCore::cleanup_available` is `sample || cleanup_enabled(RealRoots)` on
  every system. The engine asks the switch again before every plan and every move.
- **A development build has sample data on Windows.** `core_state::CAN_SANDBOX` is true on Unix and Windows.
  The sample system plays the system of the build: on Windows "Brightmere Calendar" is an entry with its own
  uninstaller that leaves its install folder below `AppData\Local\Programs` of the made-up home folder. The
  tests of `core_state`, `sample` and the commands through Tauri's IPC run on Windows too (the page address is
  `http://tauri.localhost` there). Tests that make links need the right to make them.
- **Paths are written as the system writes them.** `views::Paths::backslash` is true on Windows:
  `~\AppData\Local\Programs\Example Notes`. The native dialogs use the same text.
- **Folders outside the places.** `ScanView.outside` is the answer of `Engine::remains_outside`, asked together
  with the scan: `{ displayPath, reason }` with the reasons `needs-administrator` and `other-location`
  (`contract/enums.json`, `outsideReason`). The Leftovers screen names each folder with its reason under the
  heading "Still there, and not touched by SpiderCleaner". It is never a candidate, it has no checkbox, and while
  the list is not empty the screen never says "No leftovers found".
- **Why a row is listed.** A selectable `win-install-folder` row says that the application named this folder as
  its install folder and that no installed program names it now. One that cannot be chosen says "Another
  installed application may use it, or it is not proven to belong to this one alone."
- **Two more answers of the window.** The skip reason `in-use` ("A program in it is running, or one of its
  files is in use. Close the program and try again.") for a move, a restore or a purge that `InUse` stopped,
  and the reason `home-not-local` for a profile on a network path: the window then says that this is not
  supported, instead of an empty list. A `win-roaming-app-data` or
  `win-local-app-data` row says that a name alone proves nothing.
- **The contract** has the case `scanWindows` (`contract/scan.json`) and `systemWindows` with
  `cleanupAvailable: true`. The stand-in backend plays it: an entry of the user leaves an install folder that can
  be chosen and a folder with its name that cannot, an entry of the machine leaves a folder in `Program Files`
  that is only named.
- **The Debian package ships the polkit action** (`bundle.linux.deb.files` in `tauri.conf.json`). Its comment
  held two hyphens in a row, which made polkitd drop the file. That is repaired, and
  `crates/adapter-linux/tests/polkit.rs` reads the file for it.

#### What ran on 2026-12-25, on the tree as it is before the first push

| Where | What | Result |
| --- | --- | --- |
| Linux VM, container (Debian 13, Rust 1.100.1, Node 26.15.1) | `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -D warnings`, `cargo test --workspace --locked` | clean, 734 tests passed |
| The same container | clippy and tests as a release build: core, fsops, recovery, platform, engine, the three adapters, winsys and the app | clean, 699 tests passed. The real tests printed "NOT RUN", as they must there. |
| The same container | `npm ci`, type check, `npm test`, `npm run build`, `npm audit --omit=dev`, `cargo audit` | 161 tests passed, 0 advisories for npm. `cargo audit`: no vulnerability, 3 warnings "unmaintained" (`zbus_names`, `zvariant`, `zvariant_derive`: they come with `zbus`, which the Tauri plugins `opener` and `single-instance` use on Linux). |
| Linux VM | `actionlint` 1.7.12 over the three workflows, `shellcheck` 0.12.0 over the scripts | clean |
| Linux VM, throwaway containers | `crates/adapter-linux/tests/real/run.sh` on Ubuntu 26.04, Ubuntu 24.04 and Debian 13 | passed on all three |
| Linux VM, throwaway container | `GUI=1 scripts/real-linux-app.sh`: the apt flow and the Flatpak flow through the app layer (the Flatpak's data folder moved and put back), then one uninstall through the window | passed |
| Linux VM, containers | `scripts/release-build-linux.sh`, `release-check-deb.sh`, `release-trial-linux.sh` with the polkit file as it is in the sources | built, the package check passed, "All trials passed" on the three systems: polkitd knows the action, the window opened, apt removed everything again |
| Windows VM, debug | type check, `npm test`, `npm run build`, `npm audit`, `cargo fmt --check`, clippy and `cargo test --workspace --locked` | clean, 668 tests passed (160 web tests, 1 skipped there). Before this step: 615. The app's own tests now run on Windows too. |
| Windows VM, release | clippy and tests of the same ten packages as on Linux | clean, 645 tests passed |
| Windows VM, release, SSH session (elevated), real tests switched on | adapter-windows, winsys and the app | 233 passed: the 13 real tests of the adapter, the cleanup test (uninstalled, found, moved 4135 bytes, restored, moved again, purged) and the app layer on the real list of the machine |
| Windows VM, desktop session (not elevated) | The 13 real tests and the cleanup test with entries of the current user | passed |
| Windows VM, desktop session, the window of a release build | Two dummy programs of the current user. List, detail, the native uninstall dialog, the dummy's own uninstaller, "Verified removed", the leftovers (the install folder can be chosen and is not ticked, the folder with the program's name cannot), the native move dialog, the move, Recovery, the native restore dialog, the restore, History | done as written. The folder held the same three files afterwards. Pictures: `screenshots/windows`. |
| Mac | `cargo clippy --workspace --all-targets --locked -D warnings` (debug), `cargo test --workspace --locked` (debug, temp folders only), clippy of nine packages as a release build, which compiles the macOS binding | clean, 734 tests passed. Nothing of a release build was run. |

**Not run, and why.** No job of `ci.yml` or `release.yml`: there is no repository. Nothing of the macOS binding.
On Windows: a folder in `Program Files` in the real window (it needs an uninstall with administrator rights, and
nothing can press a UAC prompt there), "Delete for good" in the real window, a second drive (both done later: 13.20). An update from one
release to the next (done later the same day with trial builds: 13.16). The app crate was not checked as a release build on the Mac (it needs the built web UI).

**A side effect that is gone.** The tests that open a window on Tauri's mock runtime used to leave an empty
folder under the released identifier behind (`%LOCALAPPDATA%\io.spidercleaner.desktop` on Windows,
`~/.local/share/io.spidercleaner.desktop` on Linux): Tauri makes the folder for the web view's data when a
window is built. Since 13.19 a test app has the development identifier and every test window names a data
folder in the test's own temporary folder (`lib.rs`, module `test_app`). A test reads the sources for it.

### 13.16 After the review of 2026-12-25

A review found holes in the Windows cleanup and in the release pipeline. This is what changed. Where an
older section differs, this one and 13.14 are right.

- **Windows, who may be moved** (13.14, "Leftover places"): the entry's own uninstaller must have lain in the
  folder it named; other entries claim a folder also through their uninstaller, their icon and two more values,
  and through the folder's path as text; folders are compared by identity through links and short names, also
  above the profile (`WinSystem::folder_chain`, `adapter-windows/src/look.rs`).
- **Windows, a running program** (13.14, "File operations"): asked for before a move and before a purge.
  New error kinds `FsError::InUse`, `UnsupportedName`, `NotLocal`; new skip reason `in-use`; new reason
  `home-not-local` for a window without an engine.
- **Third-party notices** are bundled and shown in About (`scripts/third-party-notices.mjs`,
  `desktop/src-tauri/THIRD-PARTY-NOTICES.txt`: 466 crates and 7 npm packages on 2026-12-25).
- **The release workflow**: the Mac build is split so that no secret is present while npm or cargo run; the
  gate "CI passed" counts only a push run and asks for every testing job (since 2026-12-26 a full run,
  also one started by hand: 13.26); a tag is refused while the About
  links are off, without the notices, and in a repository the app would not ask for updates.
- **CI** mounts a folder on several volumes, so the two cross-volume tests run, and checks the notices.
- **Rust 1.101.0.** Its clippy asked for one change (a test module that was not at the end of its file).

#### What ran on the final tree

| Where | What | Result |
| --- | --- | --- |
| Linux VM, container (Debian 13, Rust 1.101.0, Node 26.15.1) | `cargo fmt --check`, clippy with `-D warnings`, `cargo test --workspace --locked`, with the small volume and the folder on several volumes | clean, 736 tests passed. Both cross-volume tests ran. |
| The same container | clippy and tests as a release build of the nine packages `ci.yml` names | clean, 610 tests passed |
| The same container | type check, `npm test`, `npm run build`, the notices check, `cargo audit`, `npm audit --omit=dev` | 170 web tests passed, notices up to date, no vulnerability (3 "unmaintained" warnings as before) |
| Linux VM | `actionlint` 1.7.12 over the three workflows, `shellcheck` 0.12.0 over the scripts | clean |
| Linux VM, throwaway containers | `crates/adapter-linux/tests/real/run.sh`; `GUI=1 scripts/real-linux-app.sh` | passed on Ubuntu 26.04, 24.04 and Debian 13; the app flow and the uninstall through the window passed |
| Linux VM, containers | `release-build-linux.sh`, `release-check-deb.sh`, `release-trial-linux.sh` | built, "is in order (24 entries)", "All trials passed" on the three systems |
| Linux VM, containers | `scripts/update-trial-linux.sh`: 0.1.0 to 0.1.1, `.deb` and AppImage | passed (docs/releasing.md, "What was tried") |
| Windows VM, debug | fmt, clippy, `cargo test --workspace --locked` | clean, 684 tests passed. The web type check and web tests were started there too, but their result was not read: count them as not run on Windows in this round (they passed on Linux). |
| Windows VM, release | clippy and tests of ten packages (the nine and recovery) | clean, 661 tests passed |
| Windows VM, release, SSH session (elevated), real tests on | adapter-windows, winsys and the app | 244 passed: the 13 real tests, the cleanup test (the dummy's uninstaller lies in its folder now: uninstalled, found, moved 232487 bytes in 5 files, restored, moved again, purged) and the app layer |
| Windows VM, desktop session (not elevated) | the 13 real tests and the cleanup test with entries of the current user | passed |
| Windows VM, desktop session | `scripts/update-trial-windows.ps1`: 0.1.0 to 0.1.1, NSIS | passed |
| Mac | fmt, clippy (debug), `cargo test --workspace --locked` (debug, temp folders only), clippy of nine packages as a release build | clean, 736 tests passed. Nothing of a release build was run. |

New tests on Windows, all against real folders: a folder whose program is running is not moved and not purged,
and is afterwards; a read-only file is moved unless it starts with `MZ`; a folder or file with a dot at the end
of its name is `UnsupportedName` and never "not found"; a root named as `\\localhost\C$\...` is `NotLocal`; a
vendor folder with another program that names only its uninstaller; a foreign folder named by an entry whose
uninstaller lies elsewhere; another entry through the short name of the profile folder and through a junction
outside the profile; an icon, a variable and an argument that name the folder.

**Two tests failed once on the Windows VM and were made steadier, not weaker.** A fixture test cancelled 40 ms
after starting a thread and expected the thread to have begun (now 400 ms of 1500). The new running-program
test moved the folder right after the program was ended and got "access denied" once: something still held the
file for a moment. It now tries again for up to 20 seconds, which is what a person would do.

**Not run, and why.** No job of `ci.yml` or `release.yml`: there is no repository. Nothing of the macOS binding.
An MSI uninstall (it ran later: 13.18), a second drive (later: 13.20), a UAC prompt, a real polkit prompt.

**The window on Windows after these changes, and the pictures (later on 2026-12-25).** The window of a release
build was driven again on the Windows VM, in the desktop session, with two dummy programs of the current user.
One kept its uninstaller in its own folder: list, detail, the native dialog with the command line, the
uninstall, "Verified removed" (about 15 seconds after the uninstaller ended, which is the settle time),
the leftover that can be chosen, the move, Recovery, the restore, then a second move while a program of the
folder was running: "Nothing was moved", skipped with the reason `in-use`. The other dummy kept its
uninstaller outside: its folder is listed as protected and cannot be chosen. All of it worked. Three things
were seen there and are changed since (13.17): the dialog said 370.2 kB where the list said 370.3 kB for the
same folder, the History called a move that was skipped "Failed", and a long path in the panel broke inside
a word. "Delete for good", an MSI and a UAC prompt were not driven then ("Delete for good" and an MSI were
later: 13.20).

### 13.17 What the picture run found, and what was changed for it (2026-12-25)

- **One size, one rule.** A size is written in decimal units with tenths rounded down and a tenth of zero
  left out (`48 kB`, `370.2 kB`), by `size_text` in Rust for the dialogs and by `formatBytes` in the window.
  Both are tested against the cases of `contract/words.json`. The window no longer uses the number format of
  the system for sizes: a dialog and a list that differ in a digit look like two folders.
- **Skipped is an outcome of its own.** `JobOutcome::Skipped`: no action was done and every one was skipped
  with its reason (a folder in use, a place that is taken, an application that is installed again, content
  that changed). Something that went wrong with nothing done is still `Failed`. The History shows "Skipped"
  as a warning with the reason at the step. After "Nothing was moved" the Leftovers screen offers "Open
  Recovery" only when the job put something there (`done > 0`).
- **One wording for a source.** The dialog and the detail panel name the install source and "Installed for"
  with the words of `contract/words.json` ("Installed program", "Windows Installer", "App package"). Since
  13.18 the same file has the two words of `installedFor` ("This user", "Not this user").
- **A path breaks at a separator.** `PathText` takes `\` as a separator as it takes `/`, so a path of Windows
  breaks after a folder name and not inside a word.
- **Where an application is installed** is shown from the home folder (`~\AppData\Local\Programs\...`),
  like every other place (`Paths::shown_text`). The confirmation keeps the command line as it will run, in
  full: the person must see what really starts. So the account name of the machine is in that dialog and
  nowhere in the window.
- **Bundled texts keep their lines.** The license and the third-party notices are shown with their own line
  breaks in a block of 100 characters that scrolls sideways in a narrow window. A line of a license text
  that was longer than that is broken at a space with its words unchanged
  (`scripts/third-party-notices.mjs`, `LINES_NOTE`). A single word that is longer, such as an address, stays
  on one line: the file has one such line today, of 111 characters. "What's new" wraps as running text.
- **The list fades out above the bar** with the count and the button, so a row under it is not cut through
  its letters.
- **The stand-in backend plays the sample system.** Its leftovers are `contract/sample.json` (above). Its
  outcome rule and the display form of a location follow Rust, and what was deleted for good does not come
  back as a leftover.

Every picture was taken again after these changes: `screenshots/desktop` and its dark set from a development
window on the Mac, `screenshots/windows` from a release build with two dummy programs, `screenshots/linux`
with `GUI=1 scripts/real-linux-app.sh`, and the README and website pictures from the interface in a browser
at two pixels per point (`scripts/mock-window.mjs`). **The Linux set is new in three ways:** the virtual
screen has a window manager, so the window and each native dialog carry the frame a desktop gives them and
the dialog picture is a capture of the screen; the Ubuntu font is installed; and the list is narrowed to the
dummy packages. It also shows, for the first time through the window on a real Linux, the dummy Flatpak:
uninstall without a password, its data folder `~/.var/app/<id>` as the leftover, the move into the recovery
folder and the restore. The script checks the folder itself after each of these steps.

**What ran after these changes (2026-12-25).** Linux VM, container: `cargo fmt --check`, clippy with
`-D warnings` (debug and release), 719 tests and 21 doc tests (debug), 739 tests as a release build, the web
UI (type check, 183 tests, build), `npm audit --omit=dev` (0 advisories), `cargo audit`, the notices check,
shellcheck over the changed script. Windows VM: clippy, 688 tests, the web UI's type check and tests (182
passed, 1 skipped). Mac: `cargo check` and clippy of the app crate and of the workspace, and the 740 debug
tests in temp folders. The Mac was the one place where the test of leftovers in folders without write
permission ran (the container works as root): its job is `Skipped` now. Still not run: every job of
`ci.yml` and `release.yml`, the macOS binding, an MSI uninstall (it ran later: 13.18), a UAC prompt, a real
polkit prompt, "Delete for good" in the window on Windows (it ran later: 13.20).

### 13.18 One real MSI uninstall (2026-12-25)

**What ran.** `crates/adapter-windows/tests/real_windows_msi.rs`, a release test build on the Windows VM, in
the signed-in desktop session, without administrator rights. Two tests, both passed:

| Step | What was seen |
| --- | --- |
| The product | Built on the spot by `tests/real/dummy-msi.ps1` with the Windows Installer object of Windows, no tool installed. "Example MSI Dummy ...", publisher "Example Software", one text file. Installed quietly by the test for the current user, into a temporary folder. |
| The list | The adapter lists it as an MSI product under its product code, with name, version, publisher and folder, and offers it. |
| The preview | `msiexec.exe /x {product code}`. The entry's own string is `MsiExec.exe /I{code}`, which is what Windows Installer writes, and it is not used. |
| The run | `native_uninstall` started `msiexec.exe` from the system folder with no quiet switch. Windows Installer asked "Are you sure you want to uninstall this product?". The test pressed Yes (`tests/real/press-msi-button.ps1`). |
| The answer | `Succeeded`: the entry was gone and the folder was gone. A quiet `msiexec /x` of the same code afterwards ended with 1605: Windows Installer did not know the product any more. |
| The other test | The same with No: Windows Installer ended with 1602, the adapter answered `Cancelled`, the entry, the file and the product were whole. |

**Why it needs a desktop, and why it is not in the CI job.** Without a quiet switch the question is a window.
Over SSH there is no desktop: the question is never answered and `msiexec` waits for ever (seen). So the
tests need a second variable, `SPIDERCLEANER_REAL_DESKTOP=signed-in`, and say "not run" without it. The job
`real-windows` does not set it, so it stays as it was: whether a hosted runner shows that window to a script
was not tried, and a job that waits two minutes and then fails would say nothing. The quiet switch was not
added to the app to make a test pass.

**How to run it.** Hold `C:\work\_gui.lock`. `cargo test --release -p spidercleaner-adapter-windows --no-run`
prints the test program `real_windows_msi-*.exe`. Start it through the GUI helper with both variables set,
`--test-threads=1 --nocapture`, from the folder `crates\adapter-windows`. About 12 seconds.

**What it found.**

- **Windows Installer writes the entry of a product for one user into the machine's list too**
  (`HKLM\...\Uninstall\{code}`, 64-bit view; nothing below `HKCU`). The adapter knew such a product only by
  the place of its entry, `Scope::Machine`, so the window said "All users" and "The uninstaller may ask for
  administrator rights by itself". Both were wrong for it. The uninstall was right and asked for nothing.
  Another user of the same computer sees that entry as well; for them `msiexec` ends with 1605.
  **Changed the same day: see "For whom an MSI product is installed" below.**
- The unit test with an MSI entry below `HKCU` described something this Windows did not write. The rule it
  tests is still wanted, because any program of the user can write such an entry. The test is now called
  `an_msi_entry_in_the_users_own_list_is_removed_by_its_code_and_never_with_more_rights` and says so.
- `msiexec` reads `NAME="value"`. The standard quoting of an argument with a space gives `"NAME=value"`, which
  opens its help window. Only the test's own install has such an argument. The adapter passes `/x` and the
  product code, which need no quotes.
- A fresh PowerShell sees the two buttons of the question as plain panes that cannot be invoked. The script
  finds them by class and number (3001 Yes, 3002 No, the same in every language) and sends the click message.

**Not run.** An MSI product for all users removed by a program without administrator rights (Windows
Installer then shows the prompt for rights, which no script here can answer), an elevated SpiderCleaner with
a desktop, a vendor's real MSI with its own dialogs, custom actions or a restart, and an MSI through the
app's window.

#### For whom an MSI product is installed (later on 2026-12-25)

**The question.** The place of an uninstall entry does not say for whom an MSI product is installed. So the
adapter asks Windows Installer itself, for every shown MSI product whose entry lies in the machine's list.

**The source.** Microsoft's pages "Installation Context", "Determining Installation Context" and
`MsiEnumProductsEx`, read on 2026-12-25. They name three contexts (for the machine, for one user unmanaged,
for one user managed) and give the functions of Windows Installer as the way to learn the context of a
product. The registry keys below `Installer\UserData\<SID>` hold the same records (seen on the test machine,
with `S-1-5-21-...` for the product of the user), but those pages do not describe them, and reading them
needs the SID of the current user, which is a call to Windows too. So the documented function is used:
`winsys::msi_contexts` is one call of `MsiEnumProductsExW` per step, with the product code, a null user
("the user of this process", so no SID is ever guessed or even read) and all three contexts. One new `unsafe`
block, in `crates/winsys/src/sys.rs`, with its SAFETY comment. It only reads. The function is in a release
build only, like the rest of that module. No new crate: one more feature of `windows-sys`.

**What the test machine answered** (a dummy product installed for the current user by a program without
administrator rights): the entry in `HKLM`, 64-bit view, none in the 32-bit view and none below `HKCU`; one
instance, "user unmanaged"; none for the machine. A product code nobody installed: no instance and no
error. A text that is no product code: an error. Asked about all users without administrator rights: refused,
which is why other users are never asked about.

**A fact, not a second scope.** `Scope` stays the place of the entry: `Machine` for every entry in `HKLM`.
`AppKey` holds it, and every rule about rights reads it. Calling such a product `Scope::CurrentUser` would
have changed those rules without anyone meaning to: the rule about an `HKCU` entry under the code of a
product of the machine would have refused the product because of its own entry; a real product and a
hand-written `HKCU` entry under the same code would have had one key, so any program of the user could have
turned the product into a "duplicate" that is not offered; and "no entry of the current user while elevated"
would have reached entries that only an administrator can write. So there is a separate value that none of
those rules reads:

- `MsiOwner` (private to `adapter-windows/src/adapter.rs`): what the answer of Windows Installer means.
- `spidercleaner_core::InstalledFor` (`this-user`, `not-this-user`): what the window is told, in
  `AppRecord::installed_for` and `UninstallPreview::installed_for`. `None` means "for whom `key.scope` says".

| Windows Installer has the product | `installed_for` | The window says | Offered | Hint about rights |
| --- | --- | --- | --- | --- |
| for the machine, once | none | "All users" | as before | yes, as before |
| for this user, unmanaged, once | `this-user` | "This user" | as before | no |
| for this user, managed (an administrator's policy), once | `this-user` | "This user" | as before | yes: what its removal asks for is not known here |
| not at all, for the machine or this user | `not-this-user` | "Not this user" | no: `not-installed-for-this-user` | none, nothing is started |
| no answer, or more than one instance | none | "All users" | as before | yes, as before |

**What the answer never changes**, each with a unit test (`adapter/tests.rs`, "for whom Windows Installer has a
product of the machine's list"):

- the key of the application and the command: `msiexec.exe /x` with the product code of the entry's own key;
- `may_ask_for_rights`, which is true for an entry in `HKLM` and false for one in `HKCU`, whatever Windows
  Installer says (`removed_as_an_entry_of_the_machine` holds the recorded start to `(Msi, true)` for every
  answer). For an MSI product the flag has no effect in practice: it allows a second start through the shell
  when Windows answers 740, and `msiexec.exe` of the system folder does not. Windows Installer asks for
  rights itself when a product needs them. The hint in the dialog is wording and is the only thing that
  follows the answer;
- `ElevatedProcess`: while SpiderCleaner is elevated, entries of the user's own list are not run and entries
  of the machine's list are, as before (`the_owner_of_a_product_changes_no_rule_about_rights`);
- the rule for an `HKCU` entry under the code of a product in the machine's list: never run, also when
  Windows Installer has that product for this user alone (the same test);
- an MSI entry in `HKCU` is not asked about at all (`only_shown_products_of_the_machines_list_are_asked_about`);
- the folder rule: an MSI product still has no install folder that can be chosen.

It can only take an application out of the offer, never put one in. At the run the list is read again, so a
product that stopped being this user's between the dialog and the start is refused. The adapter also keeps
what the confirmation showed (the command, "Installed for" and the hint about rights) and compares all three
at the run: a product that was shown as this user's and is one for all users by then is not removed
(`PreviewChanged`, test `a_product_whose_owner_changed_since_the_confirmation_is_not_removed`; added by the
review of this change). "For all users" and "no answer" show the same, so a change between those two stops
nothing.

**"Could not be read" is not an answer.** An error of Windows Installer, a context this code does not know,
more instances than a product can have, and a product for the machine and for the user at once all end as
"unknown", and nothing is claimed about this user. The list stays complete: the owner is a wording, not a
part of the list.

**Limits, said plainly.** `MsiEnumProductsEx` lists products that are "advertised or installed" (Microsoft's
words). A product that is only advertised to this user and not installed for them, for example by a policy,
is answered like an installed one and is shown as "This user". Telling the two apart needs a second function
(`MsiGetProductInfoEx`, the product state), which is not called. This changes the wording only: such a
product was offered before as well, and the command is the same. "Not this user" is the most that can be said: Windows Installer tells a program
without administrator rights nothing about other users, and an entry that was left over looks the same.
The sentence in the window names both cases. A part of the records of a product for one user lies below
`HKCU`, where programs of that user can write. What that could change is the wording, not what is started. A
person who starts SpiderCleaner with the password of another administrator runs it as that account: the
products of the signed-in user are then "not this user", which is right, because `msiexec` would not know
them.

**The contract** (12.14): `installedFor` in `enums.json` and `words.json`, `AppEntry.installedFor`,
`UninstallPreview.installedFor`, the read-only reason `not-installed-for-this-user`, the cases
`appsWindowsMsi`, `detailNotThisUser` and `uninstallMsiOwn`. The native dialog writes "Installed for:" from
the preview of the very application it asks about, else from the scope. The stand-in backend
(`?scenario=system-windows`) has one product of each kind and gives the hint as Rust does.

| Where | What | Result |
| --- | --- | --- |
| Windows VM, desktop session, not elevated | `real_windows_msi.rs`: the dummy product for the current user. Windows Installer answered "user unmanaged", the record said `this-user`, the preview said no hint, the command was `msiexec.exe /x {code}`, the uninstall succeeded, and afterwards Windows Installer had no instance. The second test: No is a cancel. | 2 passed, 11.7 s |
| Windows VM, SSH session, elevated | `real_windows.rs`, new test: an entry in `HKLM` that says it is an MSI product, under a product code Windows Installer does not have. Listed with `not-installed-for-this-user`, the preview and the run refused, the entry untouched. And the `winsys` test of the question itself. | passed (14 real tests, 22 of winsys) |
| Windows VM, both sessions | The real list of the test machine: 4 MSI products in the machine's list, all four for all users. One reading of the whole list took 6 to 7 ms with the four questions. | passed |
| Windows VM | fmt, clippy debug and release, `cargo test --workspace --locked` (696 passed), release tests of all eleven packages (729 passed, the real tests among them) | clean |
| Linux VM, container | fmt, clippy debug and release, `cargo test --workspace --locked` (748 passed), release tests of all eleven packages (768 passed), type check, 186 web tests, build, notices check | clean |
| Mac | fmt, clippy (debug, and release for ten packages without running anything), `cargo test --workspace --locked` in debug (748 passed) | clean |
| All three, again, by the review of this change (one test more) | Linux VM: fmt, clippy debug and release, debug tests 749 passed, release tests 769 passed, 186 web tests, build, notices, actionlint, shellcheck, audit. Windows VM: fmt, clippy debug and release, debug tests 697 passed, release tests 730 passed (124 of them the adapter and `winsys` with the real tests, elevated), 185 web tests and 1 skipped; in the desktop session, not elevated: `real_windows_msi` 2 passed, `real_windows` 14 passed, `real_windows_cleanup` 1 passed. Mac: fmt, clippy debug, debug tests 749 passed. | clean |

**Not run.** A product that a second user of the same computer really installed (the test machine has one
account, and accounts there are not changed for a test). A managed product. A product for the machine
through the adapter while not elevated. The new wording in the app's own window on Windows was not seen
when this was written: it was later the same day (13.20).

### 13.19 After the audit of 2026-12-25

An audit of the whole tree found defects and stale notes. This is what changed for it. Where an older
section differs, this one is right. The older sections were corrected in place where they stated something
as a fact that is no longer one.

**The engine and its crates.**

- A purge of read-only and closed folders works on Linux as a normal user (section 6, "As built").
- Recovery items stay usable when the system gives the volume another number. This changes how an identity
  is read: section 7, "As built". The limit that stays is a restore from a backup or a copied home folder.
- A marker that a crash cut off is finished by the next start (section 7).
- The reserve file and a start on a full disk (sections 7 and 8, and 13.13).
- Tests on Windows no longer leave their temporary folders: in the test worlds of fsops, recovery and the
  engine the temporary folder is the last field, so everything that holds a handle into it is dropped first.
  The test worlds of platform, the Windows adapter and the app still have the old order (below).

**Linux.** The real `pkexec`, the exit codes, the wording of a refusal, the note after a refused removal,
flatpak's locale, the session packages in the deny list, and snaps against recorded output: 13.6 and "Linux,
as built" in 13.13.

**macOS.** The kept answers of `pkgutil`, the key that no longer changes on an error (13.5), and the control
question to Launch Services ("macOS, as built"). All of it is logic that is tested with scripted answers.
The binding had still never run at that point. It ran later the same day: 13.24.

**The app.** Time limits of the updater (12.10). A job that ends in a window that was loaded again (12.5).
The notices of the shell and the note of an uninstall (12.12). The window in a small size and at 200 percent
(12.13). The sentence for an App Store application (13.4). Test windows under the development identifier
(13.15).

**CI and the release workflow.**

- Time limits: `test` 120 minutes, `real-macos`, `real-linux` and `real-windows` 60, `real-linux-app` 75,
  `window-layout` 20 (added later, 13.21). No
  cold run was ever timed: the limits are guesses until the first run. (Timed on 2026-12-25 and lowered the
  day after: 13.26.) The build cache is also saved when a job fails (`cache-on-failure`).
- CI runs for every push to a branch and every pull request. A tag starts no CI run: the gate of the release
  asks for the run of the tag's commit. (Since 2026-12-26: for a push to `main` and for every pull request,
  a push of texts skips the builds, and the gate asks for a full run: 13.26.)
- The release hands its signed files from the job `sign` to the job `draft` as the artifact `release-signed`.
  The dmg step tries `hdiutil` up to five times. The Linux build sets `APPIMAGE_EXTRACT_AND_RUN`.
- Dependabot watches `rust-toolchain.toml` (ecosystem `rust-toolchain`). It does not see the version of
  actionlint with its checksum in `ci.yml`, nor `rust-version` in `Cargo.toml`.
- `scripts/release-version.mjs --tag` refuses a tag while a page of the repository still claims one of four
  phrases such as `nothing is released` or `no download`. A phrase in a code span does not count.

**The website.** Between 481 and about 710 pixels of width the links of the header broke into several
lines and pushed the header to 118 pixels. Measured in Chromium at 22 widths from 320 to 1280 on both pages:
11 of 44 cases were broken, none is now. Below 46rem only the link to GitHub stays in the header. The table of
the groups has its roles written out, and on a narrow screen each cell shows the name of its column.

**The window is not loaded again from the web view's menu.** Found in the real window on Windows (WebView2,
release build): the page let the web view's menu through whenever any text was selected anywhere, also text
in the search field, and "Refresh" in that menu loaded the page again. Two changes. In Rust, a released
Windows build loads its page once: `main_window` notes when the app's page has finished loading, and
`may_navigate_on` then refuses every further load, the app's own address included (test
`a_released_windows_build_loads_its_page_once`). Not on macOS and Linux, and not in a development build. In
the page, `keepsContextMenu` in `App.tsx` now lets the menu through only in a text field and on the selected
text itself (test in `guards.test.tsx`). Still possible on Linux and macOS: select text, open the menu on
that text and choose "Reload". A job that ended meanwhile is named by the notice of 12.5. Not seen: the new page rule in a
real window (it was written after the window runs), and WKWebView at all.

#### What ran for it

Each line was run by the work that made the change, on 2026-12-25. Numbers are the ones those runs printed.

| Where | What | Result |
| --- | --- | --- |
| Linux VM, container, as a normal user (uid 1000) | The whole workspace, for the first time not as root: debug and release | 756 and 776 tests in 23 programs, 0 failed. The doc tests ran as root only. With the old code `remove_tree_deletes_folders_that_are_read_only_or_closed` failed there with `PermissionDenied`. |
| Linux VM, by hand | One ext4 image behind two loop devices, mounted through the first, then the second (`SPIDERCLEANER_TEST_REMOUNT`): the volume number differs, the file numbers are equal | Restore done, purge done. Then a tmpfs mounted over an item's object, with the record forged to that folder's file number: restore and purge both skipped as `Stale`. Not in CI then. The remount part is a step of the Linux test job since 13.21. |
| Linux VM, container, volume of 6 MB | `a_full_disk_can_still_be_opened_and_purged` | On the old code `Engine::open` failed with SQLite error 4874. Now: open, plan, purge of all items, a second start. |
| Windows VM, private `%TEMP%` per run | Temporary folders left by the tests | recovery alone left 138 before. core, fsops, recovery, storage, engine and winsys together leave 0 now (debug and release). One debug run of platform, the adapters and the app still left 283. Their test values now drop the temp folder last as well (a test in `desktop/tests/rules.test.ts` holds the order). Measured after that on the Windows VM with the shared `%TEMP%`: one debug run of the whole workspace still left 11, all from the app's tests. Three causes, all in test code: Tauri keeps the state of a test app after the app is dropped (nine tests; the test app now closes its engine itself), one test tied the core and its consent into a ring, and one updater test ended while a check still ran and wrote its state file afterwards. After these changes a debug run of the whole workspace left 0. A file that Windows still holds for a moment can leave a folder now and then (seen once in twelve single runs). |
| Linux VM, throwaway containers | `tests/real/run.sh`, second pass: the adapter's remove and purge through the real setuid `pkexec`, polkitd and the shipped action file. Debian 13 (polkit 126), Ubuntu 24.04 (124), Ubuntu 26.04 (127) | A rule that says yes: remove keeps the settings in `/etc`, purge removes them. A rule that says no: 127 "Not authorized", nothing changed. No rule and no agent: 127 "Error creating textual authentication agent". A test agent that answers like a pressed Cancel: 126, `Cancelled`. polkit's own terminal agent on Debian 13 and Ubuntu 24.04: a wrong password gives 127, the right one lets dpkg run. Every question polkit logged was for SpiderCleaner's action with the command `/usr/bin/dpkg --remove` or `--purge` and one dummy. |
| The same containers | A dummy Flatpak named with letters outside ASCII | Name and version are whole with `C.UTF-8`. With `C` they were `Sp?der D?mmy ??` and `1.0-?`. |
| Two throwaway virtual machines (Ubuntu 26.04.1, 24.04.5) | `snap list` recorded for the parser's tests | 11 rows, the same bytes on both systems |
| Mac | `cargo clippy --release --all-targets` for the macOS adapter (compile only), the logic tests in debug, `pkgutil --file-info` alone on a scratch folder | clean, passed. Nothing of the binding was run. |
| Linux VM, Playwright container (Chromium, stand-in backend) | `desktop/tests/window-measure.mjs` | 0 findings in 440 states (four sizes, 110 states each) |
| Windows VM, desktop session | `scripts/update-trial-windows.ps1` after the time limits: NSIS, 0.1.0 to 0.1.1, throwaway key | passed |
| Windows VM | `cargo test -p spidercleaner`, and a look for folders under the released and the development identifier before and after | 139 passed, none was made |
| Mac, then a Linux container | The steps of the jobs `macos`, `macos-package`, `sign` and `draft` of `release.yml` with a dummy `SpiderCleaner.app` (identifier under `com.example`, never started), an ad hoc signature and a throwaway key | passed: `docs/releasing.md`, "What was tried" |
| Linux VM, Playwright container | The website's two pages at 22 widths | 0 of 44 broken (11 before) |
| Windows VM, desktop session | One `npm run tauri:dev`, to read what a development run leaves | `%APPDATA%\io.spidercleaner.desktop.dev` and `%LOCALAPPDATA%\io.spidercleaner.desktop.dev`, no registry key (`docs/development.md`) |

**Not run, and why.**

- Every job of `ci.yml` and `release.yml`: there is no repository. The second pass with the real `pkexec` runs
  in the job `real-linux` without a change of the workflow, but has never run on a hosted runner.
- Nothing of the macOS binding, so also not the control question to Launch Services and the kept answers of
  `pkgutil` against the real tool.
- The Linux update trial (`.deb`, AppImage) after the time limits of the updater. It passed before them
  (13.16). It is due before the release.
- The graphical password dialog of a desktop. A typed password on Ubuntu 26.04: its polkit starts the
  password helper through a systemd socket, and the container has no systemd. The updater's own
  `pkexec dpkg -i` and the app flow test still use the stand-in.
- An uninstall on a full disk. A full disk on macOS and on Windows.
- The reload keys and the web view's menu in a packaged window on any system. A screen reader.
- The remaining Windows test worlds: the temporary folder is still not the last field in
  `crates/platform/tests/fixture.rs`, `crates/adapter-windows/src/adapter/tests.rs`, its two real tests, and
  three test modules of the app.
- A full disk at start had no sentence of its own in the window then. It has one now: 13.21.

### 13.20 Real runs on Windows after the audit: a second volume, "Delete for good", an MSI in the window (2026-12-25)

Three things of 13.19's "not run" list were run on the Windows test machine. One of them changed the code.

#### A second volume, and what it showed

The machine has one disk. A second volume was made for the run and taken away again: a virtual disk in a file
(`diskpart`: `create vdisk`, `attach vdisk`, one NTFS partition), detached and deleted afterwards. No
existing disk or partition was touched. `scripts/second-volume-windows.ps1` does all of it and runs the tests
that wait for such a volume.

**What Windows does, as seen there.**

- A rename by handle from one volume to the other answers `ERROR_NOT_SAME_DEVICE` (17), in both directions,
  for a file and for a folder, and nothing is copied (`spidercleaner-winsys`,
  `a_rename_to_another_volume_is_refused_and_nothing_is_copied`).
- Below one opened root the only way to another volume is a folder that the volume is mounted in. Windows
  shows such a folder as a junction: same tag (`IO_REPARSE_TAG_MOUNT_POINT`), and **its handle reports the
  volume number of the folder it lies in, not of the mounted volume.** So the comparison of volume numbers,
  which is the whole rule on macOS and Linux, never saw it.
- The way through a mounted folder was refused before this run as well, like every link (`SymlinkInPath`).

**The defect.** A leftover folder that held a mounted folder was read as a folder with a junction in it. It
got a fingerprint, could be chosen, and was moved into the recovery folder with the mounted folder inside it:
Windows renames a folder that holds one, and the volume is then mounted at the new place. "Delete for good"
would have removed the mounted folder as a link. Nothing on the other volume would have been deleted or
copied. But the volume would have lost the place it was mounted in, and the rule of 13.14 and of
`SkipReason::CrossesMount` ("a mount point lies inside it": never moved) did not hold on Windows.

**The change.** `spidercleaner_winsys::fs::is_volume_mount_point` reads the name a junction stores
(`FSCTL_GET_REPARSE_POINT`, from the handle of the junction itself, nothing behind it is opened). A mounted
folder names a volume (`\??\Volume{...}\`), a junction names a folder. It is the one new `unsafe` block, in
`crates/winsys`, with its SAFETY comment. An answer that cannot be read counts as "mounted". fsops uses it in
three places:

- the walk of a tree (`snapshot_tree`, `fingerprint`): a mounted folder in the tree gives `CrossVolume`. The
  scan then shows the leftover as protected ("It holds a mount point.") and the recovery folder skips it
  with `crosses-mount`. A junction that names a folder is still read as a link, as before;
- `rename_noreplace`: the mounted folder itself is not moved (`CrossVolume`);
- `remove_tree`: a delete stops at a mounted folder (`CrossVolume`) and leaves it mounted, as on the other
  systems.

**Tests.** `crates/fsops/src/windows/move_tests.rs`, `another_volume_is_never_crossed`, and the cross-volume
test of the recovery crate, which now runs on Windows too (two of its reasons have another name there:
`symlink-in-path` for what lies behind a mounted folder, `is-symlink` for the mounted folder itself). Both
need `SPIDERCLEANER_TEST_SPLIT_ROOT`, as on Linux. Before the change the fsops test printed for the same
folder: the rename of the mounted folder `Ok`, the snapshot of the tree `Ok`. Without a second volume:
`a_junction_that_names_a_volume_is_a_mounted_folder` (the bytes of a junction, read by plain code) and
`a_junction_to_a_folder_and_a_plain_folder_are_no_mounted_volume` run in every test run on Windows.

**In the window of a release build**, with the virtual disk attached as a drive:

- A dummy program installed on the second drive, with its uninstaller in its folder. Uninstalled, "Verified
  removed". Under Leftovers its folder is named ("Still there", "outside the places SpiderCleaner works in")
  and cannot be chosen. The three files in it were there afterwards.
- A dummy program in `AppData\Local\Programs`. After the uninstall its folder was offered and chosen. Then
  the second volume was mounted in a new folder inside it, and "Move to recovery folder" was confirmed in the
  native dialog: "Nothing was moved", "0 of 1 moved", skipped, "It holds a mount point." The folder and the
  mounted folder were where they were, and the recovery folder held no item. Looked for again, the folder is
  listed as protected, with the same sentence and no box to tick.

#### "Delete for good" and the keys of the native dialogs

In the window of the same release build, not elevated, with a dummy program of the current user: uninstalled,
its install folder moved into the recovery folder, chosen in Recovery, "Delete for good...". The native
dialog names the path, the size and "This cannot be undone.", and Cancel is the first button and has the
focus. The keys were typed into the dialog while it was in front (`SendKeys` from the desktop session):

| Dialog | Key | What happened |
| --- | --- | --- |
| Uninstall | Return | "Cancelled in the dialog. Nothing was changed." The entry was still there. |
| Uninstall | Escape | The same. |
| Move to recovery folder (can be undone) | Return | Moved: its confirming button is the default, as designed. |
| Delete for good | Return | Cancelled. The item's four files were still in the recovery folder. |
| Delete for good | Space bar | Cancelled. Four files. |
| Delete for good | Escape | Cancelled. Four files. |
| Delete for good | Tab, then Return | Deleted: the focus was moved to the confirming button first. |
| Delete for good | A click on "Delete for good" | "Deleted for good", "1 of 1 deleted". The item folder was gone, the journal and the `reserve` file of 1 MiB stayed. History: Uninstall, Move to recovery folder, Delete for good, each "Completed". |

So on Windows too only a deliberate press of the confirming button deletes. The table in 12.6 says so
now, and no longer "from the documentation".

#### An MSI product in the window

The dummy product of 13.18 (`tests/real/dummy-msi.ps1`), installed for the current user. The list shows it
with the source "Windows Installer". The detail panel says "Installed for: This user" and names its folder.
The native dialog says "Source: Windows Installer", "Installed for: This user" and "This is started:
msiexec.exe /x {product code}", with no hint about administrator rights. Return cancelled it. After a click
on "Uninstall" Windows Installer asked its own question, which `tests/real/press-msi-button.ps1` answered
with Yes. Within half a minute the panel said "Verified removed". The product was gone from Windows
Installer and its folder was removed by Windows Installer itself.

#### What ran

| Where | What | Result |
| --- | --- | --- |
| Windows VM, SSH session (elevated) | `scripts/second-volume-windows.ps1`: virtual disk of 64 MB, the tests of winsys (3), fsops (1) and recovery (1) that need it | passed, the disk detached and its file deleted |
| Windows VM | `cargo fmt --check`, clippy debug and release with `-D warnings`, `cargo test --workspace --locked` | clean, 722 passed |
| Windows VM | `cargo test --workspace --release --locked` | 755 passed |
| Windows VM, SSH session (elevated), real tests switched on | adapter-windows, winsys and the app as a release build | 272 passed: 81 and the 14 real tests and the cleanup test of the adapter, 26 of winsys, 142 of the app. The two MSI tests need a desktop and said so. |
| Windows VM, desktop session (not elevated) | `real_windows` (14), `real_windows_cleanup` (1), `real_windows_msi` (2, with the question of Windows Installer answered Yes and No) | passed |
| Windows VM | Web UI: type check, tests, build | 226 passed, 1 skipped |
| Windows VM, desktop session | The window of a release build (`tauri build --no-bundle`), as described above | done as written. Pictures: `screenshots/windows` 15 to 22. |
| Windows VM, desktop session | `scripts/update-trial-windows.ps1`: NSIS, 0.1.0 to 0.1.1, throwaway key, after the time limits of the updater and this change | passed |
| Linux VM, container with two mounts | The cross-volume tests of fsops and recovery (the recovery test changed its order) | passed |
| Mac | clippy and the debug tests of fsops, recovery and winsys in temp folders | clean, passed |

**Not run, and limits.**

- A folder that a volume is mounted in is told from a junction by the stored name only. A junction that
  somebody made by hand to a volume name counts as a mounted folder too and is refused, which is the safe
  side. A junction to a folder on another drive (`D:\data`) is a link like every other: it is moved and
  removed as itself, and what it points to is never touched.
- An item that already lies in a recovery folder with a mounted folder in it (moved there by a build from
  before this change, which was never released) cannot be deleted for good from the app: the delete stops at
  the mounted folder. It can be restored.
- The uninstall dialog shows the command line in full, so a picture of it shows the account name of the test
  machine. The MSI dialog does not: its command names no path.
- A dialog of another program held the foreground during the first pass of this run (a firewall question
  that an earlier development run of this project had left open). The pictures of the native dialogs were
  therefore drawn by the dialogs themselves (`PrintWindow`), and the keys of the table above were typed in a
  second pass, after that question had been answered with Cancel. The firewall rules were the same before
  and after.
- Still not run on Windows: a prompt for administrator rights (UAC), an MSI product for all users, a vendor's
  real MSI, SmartScreen, a full disk.

### 13.21 After the second round of fixes (2026-12-25)

A second round closed points that 13.19 had left open. Where an older section differs, this one is right.
The older sections were corrected in place.

**A start on a full disk has its own reason.** `unavailable` with `disk-full`, in both modes: 12.2, 13.4 and
"A full disk" in 13.13. The window does not try again by itself and has no "Try again" button.

**The reserve is given back only under the lock.** Section 7, "As built". Before this, a second engine that
started on a full disk removed the reserve file while the first was at work.

**Linux: after `pkexec` ends with 126 or 127, dpkg is asked again.** 13.8 and "What `pkexec` ends with" in
13.13. One more `dpkg-query` runs after every closed or refused prompt. A closed prompt whose package state
cannot be read is now a failure, not a cancel.

**The result of a failed uninstall keeps its lines.** The panel showed the whole text of the uninstaller
but joined its lines. `.said .path` in `styles.css` now has `white-space: pre-wrap` and
`overflow-wrap: anywhere`. The text was never shortened in the window: the limit is the adapter's 2000
characters. Tests: `screens.test.tsx` (2000 characters in 18 lines, compared character for character),
`rules.test.ts` (the rule, and no clamp in `.said` or `.result`). The stand-in backend can now play a failed
removal on Linux with the adapter's own text (`?fails=<id>`; a test reads the note from
`crates/adapter-linux/src/adapter.rs` and fails when the two differ). It plays no refusal of `pkexec`.

**CI.**

- The job `window-layout` runs `desktop/tests/window-measure.mjs` in the Playwright image `v1.66.1-noble`,
  pinned by tag and digest, with `playwright-core` of the same version (`PLAYWRIGHT_VERSION`). Time limit
  20 minutes. The release gate asks for it. Dependabot does not see this pin: `docs/releasing.md`.
- The Linux test job has two more proofs, twins of the cross-volume one. "The full-disk tests ran" fails
  when one of the small-volume tests of the engine prints that it did not run (four since the third round,
  13.22). "The remount test"
  makes one ext4 image behind two loop devices and runs the test of `SPIDERCLEANER_TEST_REMOUNT`.
- `scripts/update-trial-windows.ps1` stops at its very start when another session holds `C:\work\_gui.lock`,
  before anything is built.

#### What ran for it

Each line was run by the work that made the change, on 2026-12-25. Numbers are the ones those runs printed.

| Where | What | Result |
| --- | --- | --- |
| Linux VM, container, volume of 6 MB, as root | `cargo test --workspace --locked`, debug and release | 791 and 813 passed, 0 failed |
| The same, as a normal user (uid 1000) | The 23 test programs, debug and release, without the doc tests | 770 and 792 passed, 0 failed. The three full-disk tests of the engine ran in all four runs. |
| The same container, a copy with the old behaviour put back | The two new reserve tests | both fail (no reserve where 1,048,576 bytes are expected) |
| Linux VM, throwaway containers (Ubuntu 26.04 and 24.04, Debian 13) | `tests/real/run.sh`, both passes, with the new question to dpkg | passed. A rule that says no and a session without an agent: 127 with "Nothing was changed". An agent that cancels: 126, `Cancelled`. A wrong password (24.04, Debian 13): 127 with "Nothing was changed". |
| A throwaway container, small volume, real tests switched on | The release test of the system mode: a start on a full volume with a made-up home folder | passed once, by hand |
| Linux VM, Playwright image by digest, as uid 1001 | The commands of the job `window-layout` | 0 findings in four modes, exit 0 |
| Linux VM, as a normal user with `sudo` | The commands of the step "The remount test" | 1 passed. Without the variable: "did not run". |
| Mac, development window (identifier `.dev`, sample data) | A text of 2000 characters put into the result panel | The lines are kept, the panel scrolls, the last line and "Done" can be reached, nothing scrolls sideways |
| Windows VM | `update-trial-windows.ps1` with a lock file of the run's own | stopped after about half a second, nothing built, with and without `-SkipBuild` |
| Mac | clippy for the Linux adapter and the engine (debug, and release as a compile check), their debug tests | clean, passed |
| Mac, after the review of this round | `cargo fmt --check`, clippy for the workspace (debug), `cargo test --workspace --locked` (debug, temp folders) | clean, 791 passed, 0 failed |
| Windows VM, after the review of this round | `cargo test --workspace --locked` (debug, from a fresh folder, over SSH) | 730 passed, 0 failed. The two reserve tests of the engine passed there. The run left no folder in the temp folder (15827 before and after). |
| Linux VM, container, after the review of this round | The type check and the tests of the interface | clean, 239 passed |
| Windows VM, release build in the desktop session (WebView2) | F5, Ctrl+R, Ctrl+Shift+R and the web view's menu, before and after the load-once rule | The page's key handler stopped every key. "Refresh" from the menu loaded the page again before the rule and does nothing after it. |
| Linux VM, the app under Xvfb (WebKitGTK) | F5, Ctrl+F5, Shift+F5, Ctrl+Shift+R, Ctrl+R, Alt+Left, the mouse's back button, also while a job runs | No reload. WebKitGTK has no reload key: a build without the page's guard did not reload either. Without the menu guard the menu offers "Reload", and that resets the page. |

**Not run, and limits.**

- Nothing on GitHub: there is no repository. So the job `window-layout` and the two new steps have never run
  on a hosted runner. Not known: whether a hosted runner allows loop devices.
- The release test of the system mode on a full disk needs the small volume and the real tests together. No
  CI job has both, so it prints "NOT RUN" there.
- The answers after 126 and 127 for a package that changed, or a state that cannot be read: scripted tools
  only.
- `system_mode.rs` is part of a release build only. The debug runs on the Mac and on Windows above do not
  compile it. Its release tests ran on Linux only.
- The Windows update trial was not run again after the load-once rule and after the change of how
  `update-trial-windows.ps1` takes the lock (the script was parsed, and its lock lines were tried on a file
  of the run's own).
- `scripts/real-linux-app.sh` and the update trials were not run again.
- A full disk on macOS and on Windows, and an uninstall on a full disk: as before. (The uninstall on a
  full disk is tested on Linux since 13.22.)

### 13.22 After the third round: dpkg's whole record, and an uninstall on a full disk (2026-12-25)

**Linux, "as it was" is the whole record.** After pkexec's codes 126 and 127, and when pkexec cannot be
started, the adapter compared two things: installed or not, and the removal note. A version or a hold that
another program changed meanwhile read as "Nothing was changed". Now the list keeps, for every installed
package, the three status letters and the version as dpkg wrote them (`Reading.states`), the question after
the run asks for both (`${db:Status-Abbrev}\t${Version}`), and `package_state` returns both. Any difference
is a failure that names it and says "Not verified". An answer without both fields is not readable. Section
13.13, "What `pkexec` ends with", has the rule. Tests in `tests/logic.rs`: eight kinds of change (another
version, a hold, the error mark, three half-done states, a remove note that became a purge note, two at
once), each after 126, after 127 and without pkexec; the same letters and version as "as it was"; answers
without a version; a long version and one with control characters.

**An uninstall on a full disk.** It was untested. The new small-volume test
`an_uninstall_on_a_full_disk_is_honest_and_leaves_everything_whole` showed one fault: the engine gave the
reserve back at the start of an uninstall. When the disk then filled up while the system's uninstaller ran,
the application was gone, the record of that could not be written, and the answer was "disk full" with
nothing on record. Now an uninstall keeps the reserve until a write finds the disk full (section 7, "As
built", `Session::write`). What the test saw afterwards:

| Case | Answer | The application |
|---|---|---|
| 1. Planned with room, then the disk is full | completed | gone, on record |
| 2. Planned on the full disk (the plan takes the reserve) | completed | gone, on record |
| 3. Planned with room, full disk, no reserve | "disk full" (`Store(Full)`), before the uninstaller | installed |
| 4. Room until the uninstaller runs, full when it ends | completed (before the fix: "disk full", gone, no record) | gone, on record |
| 5. The same without the reserve | "disk full" | gone, not on record: as after a process that died there |

After all five: the items of the recovery folder are the same, the index says what the journal says, a start
on the still full disk opens or names the full disk, and a start with room finds nothing to put right, no
open job, and can clean or uninstall each application.

**What ran.**

| Where | What | Result |
|---|---|---|
| Mac | fmt, clippy for the Linux adapter and the engine (debug, and release as a compile check), their debug tests | clean; adapter 18 + 60 + 4, engine 7 + 62, 0 failed. The four small-volume tests print that they did not run there. |
| Linux VM, container, 6 MB volume, before the engine fix | The new test | failed at case 4: "the application is gone and nothing says so" |
| Linux VM, container, as root, small volume and three-volume folder as `ci.yml` makes them | fmt, clippy debug and release, `cargo test --workspace --locked` | clean; debug 802 passed, release 824 passed, 0 failed |
| The same, as a normal user (uid 1000) | The 23 test programs root built, debug and release, without the doc tests | 781 and 803 passed, 0 failed |
| The same, all four runs | The four full-disk tests and the two cross-volume tests | ran and passed, no "did not run" line, the small volume empty afterwards. The command of the CI step counts 4 passes. |
| Linux VM, throwaway containers (Ubuntu 26.04 and 24.04, Debian 13) | `tests/real/run.sh`, both passes, with the new question to dpkg | passed. Real dpkg answers `ii`, a tab, the version. 126 was a cancel and 127 said "Nothing was changed", as before. |

**Not run, and limits.**

- A package that really changed while a real prompt was open: scripted tools only, as before.
- Windows and macOS: the engine change was not built or run there in this round. The two new unit tests
  of the engine need no small volume and run on every system in CI. A full disk on Windows and macOS was
  untested then. Windows: see 13.23.
- Case 5 is a limit, not a fix: without the reserve, or when 1 MiB is not enough, an uninstall can answer
  "disk full" after the application is gone. The window's sentence for a full disk in a job says that
  SpiderCleaner stopped and that nothing is lost. It does not say that the application may be gone
  already. The list of applications shows it after the next reading.
- `scripts/real-linux-app.sh` and the update trials were not run again after the change of the question
  to dpkg.

### 13.23 After the review of the third round: a full disk on Windows (2026-12-25)

**A start on a full disk did not work on Windows.** On a full NTFS volume `Engine::open` failed with
`Store(Sqlite { code: 1546 })`, the reserve stayed where it was, and the app's start answered
`sample-damaged` where it should answer `disk-full`. 1546 is `SQLITE_IOERR_TRUNCATE`. On Windows SQLite
makes its shared file larger by setting its length (`winShmMap` calls `winHandleTruncate`, SQLite 3.55.0),
and a failure there has this code. Linux answers `SQLITE_IOERR_SHMSIZE` for the same thing, which was
already a full disk for the storage crate. Now `crates/storage/src/error.rs` reads 1546 as
`StoreError::Full` on Windows only, with a line in its unit test for both sides. Limit: a truncate of the
database that fails for another reason on Windows is called a full disk too. The engine then gives the
reserve back and tries once more, and the person reads "The disk is full".

**Case 5 on NTFS.** With the disk filling up while the uninstaller runs and no reserve, tmpfs refuses the
first record and nothing is on record. NTFS let the record of the removal through and refused the next one,
the record of the action. So the answer is "disk full" and the application is in the list of removed
applications, without a proof in memory, as after a restart. That is true, so the test accepts it:
behind an error a removal may be on record, but never for an application that is still installed. With the
reserve in place an application is still never gone behind an error.

**The sentences.** "Nothing was changed" for a start that could not open its data is "No application was
changed, and none of your files was moved away or deleted" in the window and in `SUPPORT.md` since the
third round. `docs/features.md`, `docs/safety.md` and section 13.13 said the old sentence. They say the new
one now.

**What ran for this.** Windows test machine, an NTFS volume of 32 MB in a disk file (made as
`scripts/second-volume-windows.ps1` makes its volume, used through a folder), debug build,
`SPIDERCLEANER_TEST_SMALL_ROOT` set, filter `full_disk`: engine 4 passed (cases 1, 2 and 4 completed, case 3
"disk full" with the application installed, case 5 "disk full" with the application gone and on record), app
4 passed (`a_start_on_a_full_disk_says_that_the_disk_is_full` among them). Before the change: engine 1 of 4,
app 3 of 4. The volume was empty afterwards and the disk file is removed.

**Not run, and limits.** A full disk on macOS. A release build on the small NTFS volume. The Win32 error
behind 1546 was not read. CI makes the small volume on Linux only, so the Windows result is from a run by
hand.

### 13.24 The first push, the first run of the macOS binding, and version 0.1.0 (2026-12-25)

The repository `Fahed-Alhammadi/SpiderCleaner` exists since 2026-12-25, `main` is pushed, and the website is
on GitHub Pages. The sections before this one were written before that. Where they say "there is no
repository", "not run on GitHub" or "the binding has never run", this section is the later word.

**The macOS binding ran for the first time**, in the job `real-macos` on a GitHub-hosted runner (`macos-26`),
as a release test build with dummy applications. (Since 2026-12-26 the same tests are the last steps of the
macOS entry of the job `test`: 13.26.)

- Dummy applications in `~/Applications` and in `/Applications` were moved to the Trash by the system
  (`NSFileManager.trashItemAtURL`), with their content.
- Launch Services answered the question `known_elsewhere`: yes while a second copy of the dummy existed
  outside the application folders, no after that copy was removed.
- A dummy that was running was refused and not closed.

**Still not shown on macOS**, because a hosted runner cannot show it: the refusal for a missing App
Management permission, Full Disk Access and the system's own question in front of `~/Library/Containers`,
"Put Back" in the Trash, the packaged app (signed, notarized, from the dmg) on a Mac in daily use, a move of
leftovers on a real Mac, and an update on macOS. The owner tests the packaged app by hand after the release:
[testing-on-macos.md](testing-on-macos.md). So macOS was the least tested of the three systems on that day,
and the README, the website and the changelog said so next to the download. The changelog entry of 0.1.0
still does: it is the text the released app shows. 13.25 has the result of the test by hand.

**The first CI run** was green in every job that ran. The macOS test job (the tests of the workspace on
macOS, not `real-macos`) was cancelled once for lack of a runner and was started again.

**For the release.** `REPOSITORY_PUBLISHED` is true (12.11): About lists its six links, and Settings shows
"All releases" in a build that cannot update itself. Each address was asked once and answered:
the repository, `SUPPORT.md` on `main`, the issues, the website, its privacy page, and the release page. The
sample backend of the window lists the links by default now, as Rust does (`?links=0` or `links: false`
plays a build with the switch off). The changelog has its entry `## 0.1.0 (2026-12-25)`, and the pages say
where the download is.

**Pictures.** The website changed, so `screenshots/web` was taken again and the link preview
(`Website/images/og-image.png`) was drawn again with its new line, in the Playwright image on the Linux
test machine. The website was measured from 320 to 1440 px and the window at 100 and 200 percent: nothing
found.

**Window screenshots.** `screenshots/desktop/14-settings.png` and `15-about.png` (and the dark ones) were
taken again after the switch, with a development build on macOS: Settings shows "All releases", About shows
its link rows.

**Not done for it.** No package was built again for this change. The Rust tests of the
workspace (debug and release test builds, on the Linux test machine) and the web tests ran again.

### 13.25 The released 0.1.0 on a Mac in daily use: the author's test by hand (2026-12-25 and 26)

The first time the packaged app (signed, notarized, the dmg from the release page, downloaded with a
browser) ran on a Mac that is used every day. The author did it himself, by hand, on his own Mac, with
applications he chose, along [testing-on-macos.md](testing-on-macos.md). No script took part and no log was
kept: this section is his report, not a measured run.

**Reported as working:**

- Gatekeeper accepted the app, and it started.
- An application was uninstalled and lay in the Trash afterwards (`NSFileManager.trashItemAtURL` in the
  released build, on an application that the test did not make).
- "Put Back" in the Trash returned the application.
- Leftovers were moved to the recovery folder.
- "Restore" put a leftover back.
- "Delete for good" removed three items, and the journal was consistent afterwards.
- The reload keys did not load the window again.

**Still not seen on macOS:**

- The refusal for a missing App Management permission, with its explanation and "Open Settings". macOS
  refused nothing in this test. The error number (513) is still from documentation.
- Full Disk Access and the system's own question in front of `~/Library/Containers`: nothing was reported.
- An update on macOS. That needs a second release. (Seen on 2026-12-27, 0.1.0 to 0.2.0 on the owner's Mac,
  with a second Dock icon after the restart: see the update section, "One icon in the Dock".)
- A full disk on macOS, and VoiceOver.

**What this is worth.** One Mac, one person, one version of macOS, the applications he chose. It shows that the
main path works in the released app outside a test machine. It is not a series of tests, and it is not what
Linux and Windows have: there the real system is tested automatically on test machines, with dummies, on
every push. On macOS the automatic part is the job `real-macos` on a hosted runner (13.24), which cannot
show the two permissions. ("On every push" was true on that day. Since 2026-12-26 it is every push that
changes code, and the real macOS tests are steps of the job `test`: 13.26.)

**What changed for it.** Words only: the README, `SUPPORT.md`, `SECURITY.md`, `CONTRIBUTING.md`, the guides,
the website and an entry under "Unreleased" in the changelog say this result where they said that macOS was
the least tested. The test `public-pages.test.ts` holds them to it. No code of the app changed, the version
is still 0.1.0, and no package was built.

### 13.26 CI after the first day: pushes of texts, one macOS runner per run, measured limits (2026-12-26)

The first day on GitHub (13.24) showed two faults of the workflow, not of the code. A push that changed one
sentence started every build and every test on a real system. And the newest commit of `main` ended red
twice, because GitHub had no free macOS runner. This section is what `.github/workflows/ci.yml` and
`release.yml` do since then. Nothing of the app changed.

**Changed on 2026-12-31: nothing is tested twice, and the website has its own workflow.** This part is newer
than the rest of the section. A change of `Website/` alone starts no CI run. `pages.yml` runs the website's
tests (`desktop/tests/website.test.ts`), measures its pages and publishes only when both passed. CI runs
neither. The interface tests of Ubuntu run in the job `texts` only. The macOS adapter on macOS, and the Windows
adapter with `winsys` on Windows, are built and tested as a release build once, with the real tests. The list
of jobs the release gate asks for did not change.

**Changed on 2027-01-01: a merge is not tested a second time.** Until then a merged pull request started every
job again on `main`. `scripts/ci-changes.mjs` now also looks for a pull request that passed with exactly this
code. Four things must hold: the commit of the pull request and the new commit differ in texts only, no commit
that `main` gained beside it before the merge touched code (each commit is looked at, so a change that was taken
back counts), every job of that run ran and passed, and that run is older than the one that asks (a later one
was tested with a later `main`; it matters when an old run is started again). Otherwise everything runs. The release gate did not
change then: it wanted a full run of the tagged commit itself. Since later that day it asks the same question for
the tagged commit (`scripts/ci-changes.mjs --tested`): its own run on `main` must be green, and when that run
skipped the builds, an earlier full run must have tested exactly this code. When a run of the commit failed, or
when the script is not certain, the tag is refused until a run started by hand is green.

**Changed on 2027-01-01: `main` asks for one check before a merge.** Without a required check, auto-merge merges
at once, tested or not. `main` cannot ask for the jobs by name: a change of `Website/` starts no CI run, and a
required check that never reports blocks a merge for ever. So `ci-passed.yml` starts when CI or Website starts or
ends for a pull request, and `scripts/ci-passed.mjs` writes one status, `CI passed`, on its commit. It is green when
the newest run of every workflow that started has ended well. The workflow and the script come from `main`, and
nothing of the pull request is run with its token, which can write statuses and nothing else. Both workflows start
for pull requests against `main` only, so the status never stands for the website alone when code changed too.

**A push of texts skips the builds.**

- The first job, `changes` (`scripts/ci-changes.mjs`), answers one question: did code change. The jobs
  `test` (with the real macOS tests in its macOS entry), `real-linux`, `real-linux-app` and `real-windows`
  run only when it says yes, and so does the measurement of the window in `window-layout`.
- A text is: `docs/`, `Website/`, `screenshots/`, the issue forms, a picture below `assets/`, and a
  Markdown file outside `crates/`, `desktop/`, `scripts/` and `.github/workflows/`. Everything else is
  code, also the workflows and every unknown path.
- **`CHANGELOG.md` and `LICENSE` count as code.** The app is built with both inside
  (`desktop/src-tauri/src/about.rs`), and a Rust test reads the changelog.
- **The base is the nearest earlier commit with a full run that passed**, not the commit before. So code
  whose run failed or was cancelled is still tested when a push of texts follows it. When the script
  cannot tell (no such commit among the last runs, a question to GitHub or git that failed, an empty
  list), the answer is "code".
- These jobs run on a push of texts all the same: `changes`, `texts` (the tests of the interface on
  Ubuntu, because some of them read the README, the guides, the website and the workflows), `lint`,
  `audit`, and the measurement of the website when `Website/` changed.
- A run started by hand always runs everything.
- The concurrency setting did not change: a newer run of the same branch or pull request cancels the
  older one. That fits the rule of the base. A cancelled run is no full run, so the next push tests the
  code of both commits.

**The gate of the release accepts only a full run.** A run of a push of texts is green, and it tested
nothing of the app. So the job `check` of `release.yml` no longer asks for "a successful push run". It
asks for a run of the tagged commit, for a push or started by hand, in which every job of the list in
`scripts/ci-full-run.mjs` ran and passed, as often as its matrix makes it (13 jobs). A skipped job is not
a pass. The list asks for the macOS test job by its own name too, because the real macOS tests are steps of
it: three test jobs of other systems would not do. The job `changes` asks the same script when it looks
for its base, so the two cannot drift apart. A full run from the day before, in which the real macOS tests
were still a job of their own, counts as a full run as before.
When the run of the tagged commit skipped jobs, an earlier full run of the same code counts since 2027-01-01 (above
in this section); without one, a full run is started by hand first
([releasing.md](releasing.md), "Before every tag").

**A run asks for one macOS runner, and it is Apple silicon.** Measured on 2026-12-25: this repository asked
for an Apple silicon runner (`macos-26`) 15 times, in CI and in the release workflow together. Six of these
jobs were served at once, three after ten minutes, and six were cancelled by GitHub after fifteen minutes
in the queue ("The job was not acquired by Runner of type hosted", with GitHub's notice about the capacity
of macOS arm64 runners). No setting of a workflow changes that wait. A CI run asked for two such runners:
one for the macOS entry of `test`, one for the short job `real-macos`.

*First remedy, tried and dropped: an Intel runner for the long job.* For one commit the macOS entry of
`test` ran on `macos-26-intel`, and `real-macos` stayed on `macos-26`. What the run of that commit showed,
on the evening of 2026-12-25 (UTC):

- The Intel runner came at once. The steps of the interface and clippy passed (clippy in 2 minutes).
- Then `cargo test --workspace` ran for 49 minutes, until GitHub ended the job: "The hosted runner lost
  communication with the server". No log of that step was kept, so it is not known which test it was in.
- On the next try of the same job a test of the interface failed after three minutes: it waited one second
  for a list that the slow machine had not drawn yet. The same tests passed on Linux and Windows in that
  run, and on the same kind of runner one try earlier.
- The same Rust tests, built for `x86_64-apple-darwin` and run on an Apple silicon Mac under Rosetta,
  passed quickly: 804 passed, 0 failed. So the code is right on Intel. The hosted Intel runner is too slow
  or too unsteady for this job.
- `real-macos`, a job of one minute, was cancelled twice more that evening for a missing Apple silicon
  runner. So the Intel runner had not taken that risk away either.

*What the workflow does now.* The macOS entry of `test` is `macos-26` again, and the real macOS tests are
its last four steps (named "Real macOS: ..."), not a job of their own. A run asks GitHub for one macOS
runner. The steps are the ones the job had: what the runner is, a dummy application owned by root, the
release test build of the macOS adapter with `SPIDERCLEANER_REAL_TESTS=throwaway-machine`, one test at a
time, and a list of what is left. What holds them safe is unchanged, and a test reads it from the files
(`desktop/tests/release-scripts.test.ts`):

- The tests exist only in a release test build for macOS, and each one returns at once unless
  `GITHUB_ACTIONS` is `true` and the variable has that value (`crates/adapter-macos/tests/support/mod.rs`).
- The variable is set for that one step. The steps before it, the tests of the workspace and the release
  build of the crates, run without it, as before.
- The dummy application of root is made after those steps, so they never see it.
- The step now also fails when a real test prints "NOT RUN": a variable that got lost would otherwise turn
  the real tests into tests that pass without testing.

What it costs and what it changes:

- About one minute more in the macOS test job. The adapter is compiled once more for these steps: in the
  release build of the step before, the app turns on more features of crates the adapter uses too, so
  that build cannot be reused. This is the build the job of its own made.
- When a test of the workspace fails on macOS, the real macOS tests of that run do not start. The run is
  red either way. Before, the two results came apart.
- A pull request runs them exactly when it ran them before: the condition of the job `test` is the one
  `real-macos` had.
- **CI runs the arm64 half of the universal Mac app only.** No job runs the x86_64 half. It ran once by
  hand under Rosetta (above), and the release workflow builds it.
- The two macOS jobs of the release workflow still run on `macos-26`: the machine a release is built on is
  not changed without a trial.

**The tests of the interface no longer wait against the clock.** The test that failed on the Intel runner
was not wrong about the app. Its wait polled the page for one second while the answer of the fake backend,
which had already arrived, was still to be drawn. Every wait of these tests now first hands the answers
that have arrived to React and lets it draw them, and looks at the page then (`desktop/tests/settle.ts`).
No limit was raised and no test is tried twice. On the Linux test machine the tests passed 30 times in a
row, and 10 times with half a processor core for the whole run. They did so before the change as well:
the failure of the runner could not be brought back that way. The proof is another one. With the limit of
every wait set to one millisecond, 100 tests failed before the change and one fails now, and that one
runs on a made-up clock on purpose ([development.md](development.md), "Test it", has the table).

**One Rust test could wait for good when it failed.** `a_second_engine_is_busy_while_a_job_runs`
(`crates/engine/tests/e2e/busy.rs`) holds a job at a gate while it asks a second engine. A failed assertion
in that part left the job waiting at the gate, and the test never ended. The gate now opens when the test
leaves that part, however it leaves it, and both waits have a limit of two minutes with a message. It is
not known whether this was the test the Intel runner hung in: on the Mac under Rosetta it passed.

**Pushes start a run only for `main`.** A branch is tested by its pull request. Before, a branch of this
repository with a pull request, which is every branch of Dependabot, ran the whole workflow twice. The
Rust build caches are saved only by a run on `main`. A pull request reads them and saves none, so its
caches cannot push those of `main` out of the repository's limit.

**The time limits come from measured times.** Three runs of 2026-12-25, the first from an empty cache:

| Job | Measured | Limit before | Limit now |
| --- | --- | --- | --- |
| `test` | Ubuntu 11 and 4 minutes, Windows 21 and 11 to 16, macOS on Apple silicon 14 and 7 | 120 | 45 |
| The real macOS tests, as the job `real-macos` | 48 to 88 seconds | 60 | 10 as a job. Now steps of `test`, inside its limit. |
| `real-linux`, three images | 146 to 190 seconds | 60 | 10 |
| `real-linux-app` | 283 to 330 seconds | 75 | 15 |
| `real-windows` | 133 to 160 seconds | 60 | 10 |
| `window-layout` | 232 to 244 seconds | 20 | 10 |
| `audit` | 15 to 19 seconds | 15 | 10 |

The time a job waits for a runner does not count against its limit. The limits of the release workflow
were set the same way, from the dry run and the run of the tag: `build` and `macos` 30 minutes,
`macos-package` 75 (two notarizations may each wait 30 minutes).

**Smaller changes of the same day.**

- The weekly issue for an advisory is opened by a job of its own, `audit-issue`. The job `audit`, which
  installs a tool and reads the lock files of every pull request, keeps a token that can only read.
- Every job that sets Node up reads the version from `.node-version`. The run of `v0.1.0` had built one
  release with three versions of Node 26.
- A run of a tag whose release is already published stops in `check`, before anything is built or signed
  (`scripts/release-state.mjs`). The packages are kept on a run for 3 days and the signed set for 7.
- The text of a release says first which file is for which system (`scripts/release-notes.mjs`).
- The workflow of the website runs the tests that hold the pages to facts before it publishes.
- The CI badge of the README shows the last run for a push to `main`, not the weekly run that only
  audits. The website has a page for a wrong address (`Website/404.html`), which the measurement of the
  website covers like every other page. A test holds it to absolute paths, because GitHub serves it at
  any depth (`desktop/tests/public-pages.test.ts`).

**What ran and what did not.** The commit that brought the split into code and texts and the measured
limits ran on GitHub as a full run, because it changed code. **Not run yet:** a push that changes only
texts, the gate of the release with the new list, and the macOS test job with the real macOS tests inside.
The first run of that job shows how long the entry takes, and its log is to be read as the log of
`real-macos` was ([releasing.md](releasing.md), "The first runs on GitHub"). Tests in
`desktop/tests/release-scripts.test.ts` hold the workflows to these rules, and the two scripts have tests
of their own.

### 13.27 Icons of applications, as built (2026-12-26, released in 0.2.0)

Every application shows its own icon in the window: in the list (32 points), the details (64), the result
of an uninstall and the heading of Leftovers (48), and in the rows of Recovery and History (32). The
confirmation dialogs are the system's own and stay text only: `consent.rs` did not change. The list itself
is unchanged. Icons are asked one by one afterwards, so the list comes as fast as before.

**The seam.** `PlatformAdapter::icon(&self, app: &AppKey) -> Result<Option<AppIcon>, PlatformError>`
(`crates/platform/src/lib.rs`). The default answers `Ok(None)`. It is a read: it changes nothing and runs
nothing of the application, so it takes no `MutationPermit`. `Ok(None)` stands for an application without
a picture, a picture that cannot be read or shown, and an application that is no longer installed. A row
without a picture is never an error.

**`AppIcon` holds checked bytes** (`crates/platform/src/icon.rs`). There are two ways to make one, and no
other.

- `AppIcon::from_bytes` takes the bytes of a file. At most 262144 bytes (256 KiB). A PNG is known by its
  eight signature bytes, and its first chunk must be `IHDR` with a width and a height from 1 to 1024. The
  picture is not decoded. An SVG must be UTF-8 text that contains `<svg`, of at most 131072 bytes
  (128 KiB). It is refused when it contains `<!doctype`, `<!entity`, `<foreignobject`, `<script`,
  `<iframe` or `<image` in any case of letters, and when it has more than 16 `<use`, 8 `<filter` or
  4 `<pattern`. This screen reads bytes and does not parse. It is a heuristic, not a proof, and it also
  refuses a harmless drawing that only mentions one of the words.
- `AppIcon::from_rgba` writes a PNG from plain pixels (crate `png`), with sides from 1 to 1024, and then
  passes it through the same check.

Anything else (ICO, JPEG, GIF, XPM, text that is not UTF-8) is "no icon".

**Each adapter remembers, from the last whole `inventory()`, where the icon of each listed application
is.** `icon()` reads that memory and never reads the system's list again. An application the last list
did not hold has no icon. The memory is rewritten with every inventory and is never stored.

| System | What is remembered | How it is read | No icon |
| --- | --- | --- | --- |
| macOS | The place of the bundle | The port `icon_rgba`. The binding asks `NSWorkspace` (`iconForFile`) and takes one size out of the TIFF the system writes (`icon.rs`: `order`, `from_tiff`, crate `tiff`, a TIFF of at most 8 MiB, a page of at most 1024 pixels). Asked for 128, then 64, then 32 pixels. One icon is read at a time (a lock around the AppKit calls). An application that brings no icon gets the system's general picture. | |
| Linux | The `Icon=` of a package's desktop file, or the ID of a Flatpak application | `icons::candidates` turns the name into a short list of paths: the `hicolor` theme below `~/.local/share/icons`, the Flatpak exports of the user and of all users, `/usr/share/icons`. In each the PNG of 128, 256, 96, 64 and 48 pixels, then the scalable SVG. Last `/usr/share/pixmaps`. A full path is taken only when it ends in `.png` or `.svg` and has no `..`. The port `IconFiles` reads the first candidate that is a picture. `real::RealIconFiles` follows links, reads only a plain file and never more than the limit plus one byte. The desktop's own theme, `XDG_DATA_HOME` and `XDG_DATA_DIRS` are not looked at. | Snaps, a package without `Icon=` |
| Windows | A file and the number of the icon in it: from `DisplayIcon` (`command::icon_source`), otherwise the uninstaller's own program | `icon_source` takes only a full path on a drive to a file ending in `exe`, `dll`, `ico`, `icl` or `cpl`. It refuses a variable (`%`), a network or device path, a relative path and `..`, and it never cuts the text at a space. The binding checks the path once more and calls `winsys::icon_rgba` (`PrivateExtractIconsW`, 128 pixels): the file is opened as data, no code of it runs, and what Windows made for the answer is given back before the call returns. | An MSI product that names no `DisplayIcon`, an entry that is removed through a store command |

The bindings follow the rules of 13.2: logic over a port, a thin binding that exists only in a release
build. `real::RealIconFiles` and `winsys::icon_rgba` each have a `compile_fail` doc test with a twin that
compiles. `crates/winsys` is still the only crate with `unsafe`.

**The app keeps the icons of a run in memory** (`desktop/src-tauri/src/icons.rs`, `IconCache`, held by
`AppCore` behind its own lock, so an icon read waits for no job).

- At most 512 icons and at most 32 MiB together (`MAX_KEPT_ICONS`, `MAX_KEPT_BYTES`). The oldest go first.
  Nothing is written to disk, so after a restart the memory is empty.
- SpiderCleaner's own row gets the icon the build carries (`icons/128x128.png`), by `SELF_RULES`. The
  adapter is not asked for it.
- "No icon" is not kept. The next call asks again.
- **The in-flight rule.** Only one read runs for an application at a time. A call that comes while
  another one reads the same icon answers "no icon" at once and starts no second read. So a read that
  never ends holds one thread, however often the icon is asked for. The mark is taken away when the read
  ends, also when it panics. The lock is not held while the adapter is asked.
- When the list was read anew, the icons of the listed applications are forgotten (`forget_listed`): one
  of them may have been replaced by another version. The icons of applications that are no longer listed
  stay, because the pages of a removed application still show them.
- **Before an uninstall starts, the icon is read once** on a helper thread, and the start waits for it at
  most 2 seconds (`ICON_WAIT_BEFORE_UNINSTALL`, `get_within`). So the result page, Leftovers, Recovery and
  History of the same run still show the picture of an application that is gone. No icon, or a read that
  does not answer, never stops or fails the uninstall.

**The command `app_icon`** (12.4, `commands.rs`) takes an `AppKey` and answers with raw bytes, not JSON:
the bytes of a PNG or an SVG file. An empty body means "no icon". It has no error code: no engine, an
unknown application and a failed read are all "no icon". `ipc.ts` (`appIcon`) turns the body into a
`Blob` with the type of the picture, or into `null`. The mock answers the same way from
`desktop/contract/icons.json`, which a Rust test writes from the sample system (`sample.rs`,
`SPIDERCLEANER_WRITE_ICON_CONTRACT`).

**The content security policy** has one more source for pictures: `img-src 'self' blob:`, the same in
`csp` and `devCsp` of `tauri.conf.json`. There is no `data:` and no address of the network. A Rust test in
`lib.rs` holds the policy to this.

**The window** (`desktop/src/AppIcon.tsx`) is the one place that shows an icon.

- Until the picture is there, and when there is none, a neutral tile with the first letter of the name
  stands in its place. Tile and picture have the same box, so nothing moves when the picture arrives.
- The picture has an empty `alt` and the tile is hidden from a screen reader: the name stands beside it.
- **At most four requests run at a time** (`MAX_AT_ONCE`), in the order they came. A request that has not
  answered after 10 seconds (`ANSWER_WITHIN_MS`) counts as "no icon" and gives its place to the next one.
  A refused call also counts as "no icon" and is told to nobody.
- The bytes are shown through a `blob:` address (`URL.createObjectURL`), only inside `<img>`, where the
  web view runs no script of an SVG and loads nothing from outside. There is one address for each
  application the window has seen. It is given back only when a newer picture of the same application
  took its place.
- When the list was read anew (`refreshIcons`), applications without an icon are asked once more, and
  the ones with a picture are asked again in the background. The shown picture stays until the new
  answer is there.
- Recovery: the column of the application is 196 points wide (172 below 720 points), so the name keeps
  the room it had before the icon stood in front of it.

**What ran and what did not.**

| Where | What |
| --- | --- |
| Linux, in a real window on Ubuntu 24.04 (`GUI=1 scripts/real-linux-app.sh`) | The icon of a dummy package as PNG and as SVG, the icon of a dummy Flatpak, the result page, Leftovers and Recovery |
| Linux, real tests on Ubuntu 26.04, 24.04 and Debian 13 (`real_linux.rs`: `the_icons`, `the_reader_of_icon_files`) | The adapter and the reader of icon files |
| Windows 11, in a real window on the test machine | The list and the details with the programs installed there. With dummy programs: the result page, Leftovers, Recovery and History, light and dark (dark by an emulated colour scheme) |
| Windows 11, real tests (`real_windows.rs`) | The icon of a real program is read and everything else gives none. A listed dummy shows the icon its entry names. |
| macOS, real test on a GitHub-hosted Mac (`real_macos.rs`, 2026-12-26) | A dummy without an icon of its own gets the system's general icon as a valid PNG |
| Every system | The logic of the three adapters over made-up ports, the cache, the command through Tauri's IPC on the mock runtime, the window component and the mock |

**Not tested yet.**

- (Until 0.2.2: an application with its own icon file on macOS. It failed on a real Mac, see the note at
  the top of this page.)
- (Seen on 2026-12-27: the corrected icons in a real window on macOS, on the author's Mac with the
  released 0.2.2.)
- Dark mode and 200 percent scaling in a real web view.

**The macOS binding ran on 2026-12-26**, with the push of the icons, in the "Real macOS" steps of the job
`test` on a GitHub-hosted Mac (`macos-26`). Until then it had only been compiled. `real_macos.rs` asked for
the icon of a dummy application that brings none. The system's general icon came back as a PNG that passes
the check for every icon: 10200 bytes, read in 155 ms. The test asks from its own thread, not from the main
thread, and AppKit answered there. Reading the icon changed nothing in the bundle.

### 13.28 Sizes of applications, as built (2026-12-26, released in 0.2.0)

The list of applications has a Size column, and the details show the size too. The details of the opened
application also show "Data it keeps": the folders that carry its exact identifier, with their sizes. Both
are for showing only. Like the icons they are asked one by one after the list, so the list comes as fast as
before. The dialogs did not change, and neither did the flow after an uninstall.

**Measuring a tree: `FsRoot::measure_tree`** (`crates/fsops`, `unix.rs` and `windows.rs`).

```rust
pub struct TreeMeasure { pub bytes: u64, pub entries: u64, pub complete: bool }
impl FsRoot {
    pub fn measure_tree(&self, rel: &RelPath, limits: TreeLimits) -> Result<TreeMeasure, FsError>;
}
```

- A read: it takes no `MutationPermit`. `TreeMeasure` has no digest and no identity, so no plan and no move
  can be made from it. A plan uses `TreeSnapshot`.
- The path to `rel` is walked as for every operation. A link as the last name is `SymlinkInPath`, a missing
  name `NotFound`. A single file gives its length and one entry.
- Below the folder nothing is an error. Only metadata is read: names from an opened folder, the status of
  the object itself, a folder opened without following and checked by identity. `bytes` is the lengths of the
  regular files added up, the measure the Leftovers page uses. A link (on Windows also a junction) counts as
  one entry with no bytes and is never followed.
- A folder that is closed or went away, something on another volume, a name that cannot be read and a limit
  each end their branch and set `complete: false`. The numbers are then a lower bound.
- **The limits** are `TreeLimits::default()`: `max_entries` 200000 and `max_depth` 64 (never more than
  `HARD_MAX_DEPTH`). `max_entries` is one budget for the whole walk: every name read from a listing counts
  against it when it is read, and when it is used up, reading stops in every folder. The names of a level
  are not collected: only the names of its folders are kept until the listing is closed. So a walk reads and
  holds about 200000 names at most, whatever the shape of the tree. A folder below the depth limit is not
  read.

**The size of an application: `AppSize` and `PlatformAdapter::size`** (`crates/platform/src/lib.rs`).

```rust
pub struct AppSize { pub bytes: u64, pub complete: bool }
fn size(&self, _app: &AppKey) -> Result<Option<AppSize>, PlatformError> { Ok(None) }
```

`Ok(None)` stands for "not known", for a number that cannot be right and for an application that is no
longer installed. It is never shown as zero and never an error. As with icons, each adapter answers from
what the last whole `inventory()` remembered. A key from outside is never turned into a path.

| System | Where the number comes from | No size |
| --- | --- | --- |
| macOS | `measure_tree` over the bundle, through the opened root of its folder, with `TreeLimits::default()`. The adapter's lock is given back before the walk, so a list or an icon does not wait for it. `complete: false` over a limit, across a volume or at a closed folder. | A bundle that went away or that a link replaced |
| Linux | A package: `${Installed-Size}`, the last field of the `dpkg-query` format (13.6), times 1024 (`parse::installed_bytes`). It is the estimate of whoever built the package. A Flatpak application: the `size` column of `flatpak list`, which GLib rounds to one decimal of its unit (`parse::flatpak_size`: `1.5 MB` is read as 1500000). Several rows of one ID are added up, and a row that cannot be read makes the sum incomplete. `size()` runs no tool and reads no file. | Snaps. An empty field, 0, anything that is not a plain number, any form the formatter does not print |
| Windows | `EstimatedSize` of the uninstall entry, in KiB, read with the list (`RawEntry.estimated_size_kib`, `real::dword`: only a `REG_DWORD` counts). The installer's own statement: it can be rough or out of date, and it is given as complete. | No value, 0, all bits set, a value of another type, an entry that is removed through a store command |

The fixture answers with a fixed, made-up number per sample application (`fixture/sample.rs`). One sample per
platform has no size (the one without an icon) and one always answers "more than".

**"Data it keeps": `Engine::measure_data`** (`crates/engine/src/measure.rs`).

```rust
pub struct DataMeasure { pub supported: bool, pub places: Vec<DataPlace>, pub complete: bool }
pub struct DataPlace {
    pub place: PlaceId,
    pub display_path: String,
    pub bytes: Option<u64>,
    pub entries: Option<u64>,
}
impl Engine {
    pub fn measure_data(&self, app: &AppKey) -> Result<DataMeasure, EngineError>;
}
```

It is the mirror image of the leftover scan. The scan works on an application that is verified gone and
makes candidates. This works on an application the list names right now and makes numbers.

- The application must be in the list the adapter gives now, otherwise `PlatformError::NotFound`. Every call
  reads the whole list for that.
- The rows are those of the exact-identifier table (section 4) for this system and this source, with the
  name forms `Id` and `IdWithSuffix` only: the eight `~/Library` places for `AppBundle`, and
  `~/.var/app/<id>` for `Flatpak`. Every other source has no such row and answers `supported: false`
  (Windows entries and MSI products, `Deb`, `Snap`, `PkgReceipt`, `Homebrew`). So does an identifier that
  fails `id_qualifies`, and an application that is never offered (the adapter's blocker for itself, a system
  component or a security product, and `SELF_RULES` once more).
- A name is taken only when `match_name` says `NameMatch::Exact`, from the listing of the place, compared
  byte for byte. The engine's own folders and the folders around them are nobody's data.
- A place is measured with `measure_tree` when it is of the kind the table says (so never a link) and lies on
  the volume of the engine's folder. Afterwards its identity must still be the one that was listed. Anything
  else is listed with `bytes: None` and `entries: None` ("Not measured") and makes `complete` false. A place
  that holds nothing is not listed.
- **`opens_only_after_uninstall`**: a folder in `~/Library/Containers` (`PlaceId::MacContainers`) is named from
  the listing of `Containers` and never opened while its application is installed. Opening it can make macOS
  ask the user for access to the data of other applications, and nothing the user did asks for that. So an
  application with a container always answers `complete: false`. The leftover scan differs on purpose: the
  user starts it after an uninstall, and it must read the folder to offer it. A test holds this rule to
  every row of the macOS table that lies below a `Containers` folder.
- **Nothing here can lead to a move.** No candidate and no scan is made, nothing is kept in the engine,
  nothing is written, no permit and no lock is taken. `DataPlace` holds a path as text and no `RelPath`, no
  identity and no fingerprint. Two `compile_fail` doc tests on `DataMeasure` (it cannot be given to
  `plan_cleanup` or `scan_leftovers`) and one on `DataPlace`, each with a twin that compiles, hold this by
  type. A further test reads the file's code for words that would mean it began to plan, move or store. That
  one is a tripwire, not the guard.
- The switch of the exact-identifier rule (13.10) is not read: it is about choosing and moving. The adapter's
  `known_elsewhere` is not asked either: for an installed application it would find the application itself.
  The scan and every move still ask.

**The commands `app_size` and `app_data`** (12.4, `commands.rs`, `core_state.rs`, `dto.rs`). Both take an
`AppKey`, both only read, and neither has an error code.

```
app_size -> { "bytes": number | null, "complete": boolean }
app_data -> { "state": "measured" | "unsupported" | "busy" | "gone",
              "places": [{ "displayPath": string, "bytes": number | null, "entries": number | null }],
              "totalBytes": number, "complete": boolean }
```

- `bytes: null` is "not known": no engine, an unknown application, a failed read. `complete: false` is "more
  than". `totalBytes` is the known `bytes` of the places added up.
- `busy`: a job runs or a confirmation is open (the job may be moving those very folders), or another call
  measures the same application. `gone`: not listed any more, or the engine could not look at it.
  `unsupported`: `supported: false`. Places come only with `measured`.
- No `PlaceId`, no path below the root and no identity leaves Rust (a test reads the JSON for them).

**The memory and the turns** (`desktop/src-tauri/src/sizes.rs`, held by `AppCore` behind their own locks).

- `SizeCache` keeps at most 4096 sizes (`MAX_KEPT_SIZES`), the oldest go first. Nothing is written to disk.
  "Not known" is not kept. What `app_data` answers is never kept: the folders change while the application
  runs.
- **The in-flight rule**, as for icons: one measurement per application at a time (`Measuring`, `Mark`). A
  second call for the same application answers "not known" (`app_size`) or `busy` (`app_data`) at once. The
  mark goes when the measurement ends, also when it panics.
- **The generation counter.** When the list was read anew, the sizes of the listed applications are
  forgotten (`forget_listed`), and the counter goes up. A measurement that began under an older number is
  given to its caller and not kept: it may be the size the application had before.
- **The turn gate** (`Turns`, `Turn`): at most four sizes (`MAX_SIZE_MEASUREMENTS`) and two measurements of
  data (`MAX_DATA_MEASUREMENTS`) run at once, whoever asks. A further one waits on its own thread, with no
  lock held, until one ends. A size that is in memory is answered without waiting. `app_data` asks once more
  whether a job runs after it got its turn.

**The contract.** `desktop/contract/sizes.json` holds, per platform and identifier, what `app_size` and
`app_data` answer for the sample system. A Rust test writes and checks it (`sample.rs`,
`the_stand_in_of_the_web_interface_shows_the_sizes_of_the_sample_system`). After a change of the sample
system, run that test with `SPIDERCLEANER_WRITE_SIZE_CONTRACT` set to a file name and copy the file to
`desktop/contract/sizes.json`. The mock answers from it. The stand-ins for a real system have their own
numbers in `src/mock/sample.ts`. The shapes are also in `contract/apps.json`, `commands.json` and
`enums.json`.

**The window.**

- `desktop/src/AppSize.tsx` is the one place that shows the size of an application: `AppSizeCell` in the
  list, `AppSizeFact` in the details. Nothing is shown until the first answer. "Not known" is a dash in the
  list, with the words for a screen reader, and "Not known" in the details. "more than" stands on a small
  line above the number in the list.
- `desktop/src/inTurn.ts` gives calls their turn. Icons and sizes each have their own queue of **four at a
  time** (`MAX_AT_ONCE` in `AppIcon.tsx` and in `AppSize.tsx`), so at most four and four calls are open. A
  size that has not answered after 10 seconds (`ANSWER_WITHIN_MS`) gives its place to the next one and
  counts as "not known" until it answers: a late size is still taken.
- When the list was read anew (`refreshSizes`), the listed applications are asked again in the background.
  The number that is shown stays until the new answer is there.
- "Data it keeps" (`screens/Applications.tsx`) is asked when a panel opens and again when the list was read
  anew. `measured` with places shows "Data it keeps: X in N places", each place with its size or "Not
  measured", and the note "Information only. What is left after the uninstall is shown under Leftovers."
  `measured` without places shows one line that nothing was found. Every other answer and a refused call
  show nothing. There is no checkbox and no button in the block.
- **The columns** (`styles.css`). The Size column is 96 points wide and stands between Source and Status.
  Source is left out beside the open detail and below 1120 points. Version is left out beside the open
  detail up to 1215 points, and below 720 points. Size is left out only below 560 points. The detail names
  all three.
- **The Uninstall button sticks to the bottom of the details panel** (`.panel-actions.stay`), so it stays in
  sight above a long list of places. Below 720 points of width or 480 of height it stands still at the end.

**What ran and what did not.**

| Where | What |
| --- | --- |
| macOS, Linux and Windows | The unit tests: `measure_tree` on a real file system in temp folders (limits, links, another kind, a closed folder), the logic of the three adapters over made-up ports, the engine (`tests/e2e/measure.rs`: the numbers of "Data it keeps" equal what the leftover scan reports for the same folders after the uninstall; a container is named and never opened; measuring writes nothing; the scan and the cleanup are the same after a measurement), the cache, the turns, and the commands through Tauri's IPC on the mock runtime |
| Linux, real tests on Ubuntu 26.04, 24.04 and Debian 13 (`real_linux.rs`: `the_sizes`) | The size of a dummy package equals the `Installed-Size` of its control file times 1024. The size of a dummy Flatpak is within flatpak's rounding of what `flatpak info --show-size` says. A package that names no size has none. |
| Windows 11, real tests (`real_windows.rs`: `a_listed_dummy_has_the_size_its_entry_states`) | `EstimatedSize` is read as written. 0, all bits set, a text, a number of 64 bits and no value are all "not known". |
| Node | The window component, the screen, the mock and the contract (`app-size.test.tsx`, `flow.test.tsx`, `mock.test.ts`, `contract.test.ts`, `rules.test.ts`) |
| Linux, the real release window on Ubuntu 24.04 (`scripts/real-linux-app.sh` with `GUI=1`, passed twice on 2026-12-26) | The Size column: a dummy package shows 43 kB (its `Installed-Size` of 42, times 1024), packages without the field show the dash. The details of a package show the size and no "Data it keeps". The details of the dummy Flatpak show "Data it keeps: 30 kB in 1 place" with `~/.var/app/org.example.SpiderDummy`. After the uninstall the Leftovers page, the move dialog and Recovery report the same 30 kB. The click positions of `scripts/real-linux-app-gui.sh`, moved for the longer details, are confirmed by these runs. |
| Windows 11, the real release window on the test machine (2026-12-26) | 21 rows, 15 with a size and 6 with the dash, every one equal to the entry's `EstimatedSize` times 1024. Details with a size and with "Not known", no "Data it keeps" for either. The Uninstall button fully visible and clickable at 1120 x 760 and at the minimum window. Light and dark (dark through an emulated colour scheme). |
| Windows 11, the rest | The real tests passed. The fsops test of a closed subfolder ran in a session without administrator rights and passed. `scripts/second-volume-windows.ps1` passed. |
| The whole workspace | Linux: 987 tests in a debug build and 1009 in a release build. Windows: 879 and 922. Web: 330 on Linux, 324 and 3 skipped on Windows. |

**Not tested yet.**

- A "more than" size and a "not measured" folder in a real window: the dummies do not produce them.
- A large bundle on a real macOS, and the sizes in a real window there. The walk itself ran on the GitHub
  runner with the push of this change (`real_macos.rs`, run 51958858792: the dummy measured 460 bytes,
  complete, and reading it changed nothing).
- Whether macOS asks for access when only the names in `~/Library/Containers` are listed.
- How accurate the sizes are that installers record.
- A real web view at 200 percent.

### 13.29 Sort, the Show filter and the install date, as built (2026-12-27, released in 0.2.1)

The owner chose design B with the install date: column heads that sort, a Sort menu, the date in the details.

**The date.** `AppRecord.installed: Option<InstalledWhen>` (`core/src/app.rs`). `InstalledWhen::Day { year, month,
day }` is a calendar day without a zone, `InstalledWhen::At { ms }` an instant. The constructors answer `None`
outside 1980 to 2199. It is read with the list, takes no permit and decides nothing: no offer, blocker or plan
reads it.

| System | Where it comes from | Not known |
|---|---|---|
| macOS | `MacSystem::added_ms`: `NSURL resourceValuesForKeys` with the key `NSURLAddedToDirectoryDateKey`, named by its text (reading the constant is not a safe call). Asked once per shown row after the copies were folded. | The system names none. |
| Windows | `RawEntry.install_date`: the entry's `InstallDate` text, only as eight digits `YYYYMMDD` of a day that exists. | No value, another form, MSIX. |
| Linux | One more question to dpkg-query: `-W -f '${binary:Package}\t${db-fsys:Last-Modified}\n'` (dpkg 1.19.3 and later), read leniently. | dpkg fails or prints nothing for the field (the list stays as complete as before), Flatpak, snap. |
| Sample | Made-up days in `fixture/sample.rs` (`INSTALLED_ON`), one sample without. `contract/sizes.json` carries them to the stand-in of the window. | |

**The window.** `src/sortApps.ts` holds the six orders and the rule: not known at the end in both directions,
equal ones by name, "more than" as its number. `useAppSizes` (`AppSize.tsx`) asks for the sizes of the shown
rows while the list is sorted by size and draws again when one arrives; the count line then says "Measuring
sizes: 3 of 8". The order is kept per backend in memory (`keptOrder`), never stored. The heads of Name and
Size are buttons inside the `th`, which carries `aria-sort`. A calendar day is shown as that day; an instant
as its day in this computer's time (`formatInstalled`).

**Tests.** `core` (days and instants at the limits), each adapter's logic (a date, no date, a bad date, and
that a date changes nothing else), `tests/sort.test.tsx` (the rule and the window), the contract cases in
`apps.json` (one day, one instant, one null), `window-measure.mjs` (it found the head buttons 22 points high;
they are 24 now).

**Not tested yet.** The read on a real macOS (it compiles only in a release build for macOS; the hosted runner
runs it with the next push). The registry read on a real Windows and the dpkg question on the three
distributions: see the changelog entry for what was run.

