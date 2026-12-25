//! The engine: plans, jobs, the lock, and what happens when the lock is taken.

use crate::lock::{EngineLock, LockGuard};
use crate::ports::{EnginePoint, EnginePorts};
use crate::report::{
    ActionReport, HistoryEntry, Progress, Reason, Stage, StartupReport, Summary, UninstallSummary,
};
use crate::{EngineError, scan};
use spidercleaner_core::exact_id::other_owner;
use spidercleaner_core::{
    AppId, AppKey, CancelToken, CandidateId, FileIdentity, Fingerprint, Inventory, ItemId, JobId,
    JobOutcome, JobState, LeftoverScan, MutationPermit, NotRemoved, ObjectKind, PLAN_FORMAT,
    PLAN_TTL_MS, Plan, PlanAction, PlanBody, PlanDigest, PlanError, PlanId, PlanKind, PlanState,
    PurgeContent, RelPath, ScanId, SkipReason, TransitionError, VerifiedRemoval, verify_removal,
};
use spidercleaner_fsops::{FsError, FsRoot, TreeLimits};
use spidercleaner_platform::{PlatformAdapter, PlatformError};
use spidercleaner_recovery::{
    EntryState, ItemOutcome, ManifestIndex, QuarantineRequest, Recovery, RecoveryError,
    RecoveryItem, object_now, read_items, read_manifest_index, set_damaged_journal_aside,
};
use spidercleaner_storage::{
    ActionKind, ActionOutcome, JobKind, JobRow, RecoveryItemRow, RemovedAppRow, Store, StoreError,
};
use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};

/// The lock file in the data folder.
pub const LOCK_FILE: &str = "engine.lock";
/// The database in the data folder.
pub const DB_FILE: &str = "spidercleaner.db";
/// The recovery folder in the data folder.
pub const RECOVERY_DIR: &str = "recovery";
/// How many scans an engine keeps. A cleanup can be planned only from one of them. The oldest
/// goes first.
pub const MAX_KEPT_SCANS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineConfig {
    /// The engine's own folder, below the adapter's root. Created if it is not there (its
    /// parent must exist).
    pub data_dir: RelPath,
    /// How much of a folder is read when it is fingerprinted.
    pub tree_limits: TreeLimits,
}

impl EngineConfig {
    pub fn new(data_dir: RelPath) -> Self {
        Self {
            data_dir,
            tree_limits: TreeLimits::default(),
        }
    }
}

/// One engine on one data folder. It can be shared between threads. One job runs at a time.
pub struct Engine {
    pub(crate) adapter: Arc<dyn PlatformAdapter>,
    pub(crate) root: Arc<FsRoot>,
    pub(crate) permit: MutationPermit,
    pub(crate) ports: EnginePorts,
    pub(crate) limits: TreeLimits,
    pub(crate) data_dir: RelPath,
    pub(crate) recovery_dir: RelPath,
    pub(crate) data_identity: FileIdentity,
    store: Mutex<Store>,
    /// The scans this engine made, newest last. A cleanup is planned from one of these and from
    /// nothing else: what a caller holds or sends back is never trusted.
    scans: Mutex<VecDeque<LeftoverScan>>,
    lock: EngineLock,
    /// One job at a time in this process. The lock file alone would let a second thread in.
    running: Mutex<()>,
    stopped: AtomicBool,
    startup: StartupReport,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("data_dir", &self.root.display_path(&self.data_dir))
            .finish_non_exhaustive()
    }
}

/// The lock, held, with the recovery folder opened under it.
struct Session<'a> {
    engine: &'a Engine,
    recovery: Recovery,
    /// Set for an uninstall: the reserve stays where it is until a write finds the disk
    /// full, and goes back to the disk then. See [`Session::write`].
    reserve_on_demand: bool,
    _lock: LockGuard<'a>,
    _running: MutexGuard<'a, ()>,
}

impl Engine {
    /// Opens the data folder, the database and the lock file, and brings what an earlier
    /// process left unfinished to a known state.
    ///
    /// If another engine holds the lock, this one opens all the same and reads only:
    /// [`startup`](Self::startup) says so, and a job gets [`EngineError::Busy`] until the lock
    /// is free.
    ///
    /// If the journal of the recovery folder is damaged, this one opens all the same:
    /// [`startup`](Self::startup) names the line in `journal_damaged`. Nothing was changed.
    /// The list of applications, the history and
    /// [`recovery_items_from_manifests`](Self::recovery_items_from_manifests) work. Every job
    /// gets `EngineError::Recovery(RecoveryError::JournalCorrupt)` until
    /// [`rebuild_journal`](Self::rebuild_journal) was called.
    pub fn open(
        config: EngineConfig,
        adapter: Arc<dyn PlatformAdapter>,
        permit: MutationPermit,
        ports: EnginePorts,
    ) -> Result<Engine, EngineError> {
        let root = Arc::clone(adapter.root());
        // A debug build has no other adapter and no other kind of root. Checked here once
        // more, so that a mistake elsewhere cannot get past the engine.
        #[cfg(debug_assertions)]
        if adapter.kind() != spidercleaner_platform::AdapterKind::Fixture
            || root.mode() != spidercleaner_fsops::RootMode::Sandbox
        {
            return Err(EngineError::NotASandbox);
        }
        let data_dir = config.data_dir;
        if data_dir.is_root() {
            return Err(EngineError::BadDataDir);
        }
        let data_identity = match root.stat(&data_dir) {
            Ok(stat) if stat.kind == ObjectKind::Directory => stat.identity,
            Ok(_) => return Err(EngineError::BadDataDir),
            Err(FsError::NotFound) => root.create_private_dir(&permit, &data_dir)?,
            Err(e) => return Err(e.into()),
        };
        let lock = EngineLock::new(root.open_lock_file(&permit, &data_dir.join(LOCK_FILE)?)?);
        // SQLite opens its file by path. The path was just walked by handle without a link in
        // it, and the last name is not followed by SQLite either.
        let db = data_dir.join(DB_FILE)?;
        match root.stat(&db) {
            Ok(stat) if stat.kind == ObjectKind::File => {}
            Ok(_) => return Err(EngineError::BadDataDir),
            Err(FsError::NotFound) => {}
            Err(e) => return Err(e.into()),
        }
        let recovery_dir = data_dir.join(RECOVERY_DIR)?;
        let db_path = root.display_path(&db);
        let store = open_store(&root, &permit, &lock, &recovery_dir, || {
            Store::open(&db_path)
        })?;

        let mut engine = Engine {
            adapter,
            root,
            permit,
            ports,
            limits: config.tree_limits,
            data_dir,
            recovery_dir,
            data_identity,
            store: Mutex::new(store),
            scans: Mutex::new(VecDeque::new()),
            lock,
            running: Mutex::new(()),
            stopped: AtomicBool::new(false),
            startup: StartupReport::default(),
        };
        let settled = match engine.settle_now() {
            // The reserve is given back under the lock only. `Busy`: another engine took
            // the lock meanwhile, and this one reads only, as below.
            Err(e) if e.disk_is_full() => engine
                .give_reserve_back()
                .and_then(|()| engine.settle_now()),
            other => other,
        };
        let startup = match settled {
            Ok(report) => report,
            Err(EngineError::Busy) => StartupReport {
                read_only: true,
                ..StartupReport::default()
            },
            // The objects and their manifests are on the disk. Refusing to open would hide
            // them from the user. Nothing is changed until a person asks for the rebuild.
            Err(EngineError::Recovery(RecoveryError::JournalCorrupt { line })) => StartupReport {
                journal_damaged: Some(line),
                ..StartupReport::default()
            },
            Err(e) => return Err(e),
        };
        engine.startup = startup;
        Ok(engine)
    }

    /// What was found and done when this engine was opened.
    pub fn startup(&self) -> &StartupReport {
        &self.startup
    }

    /// Takes the lock and brings unfinished work of an earlier process to a known state. Every
    /// job does this by itself before it starts. `Busy` when the lock is held.
    pub fn reconcile(&self) -> Result<StartupReport, EngineError> {
        let result = self.settle_now();
        self.seen(result)
    }

    fn settle_now(&self) -> Result<StartupReport, EngineError> {
        let mut session = self.session()?;
        let report = session.settle()?;
        session.keep_reserve();
        Ok(report)
    }

    /// Starts a new journal when the old one is damaged. A person must have asked for it.
    ///
    /// Under the lock: the damaged journal is renamed to `journal.corrupt-<time>.jsonl` (kept,
    /// never deleted), a new journal is started, and every item folder whose manifest and
    /// object are whole is taken into it as `committed`. Item folders that are not whole are
    /// listed in `orphans` and left alone. What only the old journal knew is lost: which items
    /// needed attention, and the records of what was restored or purged.
    ///
    /// When the journal is not damaged, this is the same as [`reconcile`](Self::reconcile).
    pub fn rebuild_journal(&self) -> Result<StartupReport, EngineError> {
        let result = (|| {
            let (lock, running) = self.locks()?;
            let set_aside = set_damaged_journal_aside(
                &self.root,
                &self.permit,
                &self.recovery_dir,
                self.ports.clock.as_ref(),
            )?;
            let mut session = self.open_session(lock, running)?;
            let mut report = session.settle()?;
            report.journal_rebuilt = set_aside;
            Ok(report)
        })();
        self.seen(result)
    }

    // ---- reading ----

    /// The installed applications, as the adapter reports them now.
    pub fn inventory(&self) -> Result<Inventory, EngineError> {
        Ok(self.adapter.inventory()?)
    }

    /// The items of the recovery folder that have not ended, from its journal.
    pub fn recovery_items(&self) -> Result<Vec<RecoveryItem>, EngineError> {
        match read_items(&self.root, &self.recovery_dir) {
            Ok(items) => Ok(items),
            // No job has run yet: there is no recovery folder.
            Err(RecoveryError::NotRecoveryDir | RecoveryError::Fs(FsError::NotFound)) => {
                Ok(Vec::new())
            }
            Err(e) => Err(e.into()),
        }
    }

    /// The items of the recovery folder as the manifests alone give them, without the journal.
    /// For when the journal is damaged. Reads only.
    pub fn recovery_items_from_manifests(&self) -> Result<ManifestIndex, EngineError> {
        match read_manifest_index(&self.root, &self.recovery_dir) {
            Ok(index) => Ok(index),
            Err(RecoveryError::NotRecoveryDir | RecoveryError::Fs(FsError::NotFound)) => {
                Ok(ManifestIndex::default())
            }
            Err(e) => Err(e.into()),
        }
    }

    /// The same items as the database has them: a quick list for showing. The journal is the
    /// truth. The two are compared and put right each time the lock is taken and after each job.
    pub fn recovery_index(&self) -> Result<Vec<RecoveryItemRow>, EngineError> {
        Ok(self.store()?.recovery_items()?)
    }

    /// The newest jobs with the results of their actions, newest first.
    pub fn history(&self, limit: u32) -> Result<Vec<HistoryEntry>, EngineError> {
        let store = self.store()?;
        let mut out = Vec::new();
        for job in store.recent_jobs(limit)? {
            let actions = store.action_results(job.id)?;
            out.push(HistoryEntry { job, actions });
        }
        Ok(out)
    }

    /// A stored plan and its state, or `None` when there is no such plan. Reads only: the plan
    /// is not started, changed or used up. The history uses it to name the application of a job.
    pub fn plan(&self, id: PlanId) -> Result<Option<(Plan, PlanState)>, EngineError> {
        Ok(self.store()?.load_plan(id)?)
    }

    /// Every application whose removal was verified.
    pub fn removed_apps(&self) -> Result<Vec<RemovedAppRow>, EngineError> {
        Ok(self.store()?.removed_apps()?)
    }

    /// What is left of an application whose removal is verified. Reads only. See `scan.rs`.
    ///
    /// The engine keeps the scan (the newest [`MAX_KEPT_SCANS`]). The copy that is returned is
    /// for showing. [`plan_cleanup`](Self::plan_cleanup) takes the scan's ID and works on the
    /// engine's own copy.
    pub fn scan_leftovers(&self, removal: &VerifiedRemoval) -> Result<LeftoverScan, EngineError> {
        let scan = scan::scan(self, removal)?;
        let mut kept = self.scans.lock().map_err(|_| EngineError::Stopped)?;
        while kept.len() >= MAX_KEPT_SCANS {
            kept.pop_front();
        }
        kept.push_back(scan.clone());
        Ok(scan)
    }

    // ---- plans ----

    /// A plan to uninstall one application. Runs the preflight: an application with a blocker
    /// gets no plan.
    pub fn plan_uninstall(&self, app: &AppKey) -> Result<Plan, EngineError> {
        self.alive()?;
        let preflight = self.adapter.preflight(app)?;
        if let Some(reason) = first_blocker(&preflight) {
            return Err(EngineError::Blocked(reason));
        }
        let action = PlanAction::NativeUninstall {
            app: app.clone(),
            version: preflight.app.version.clone(),
        };
        self.seal_freeing(
            PlanKind::Uninstall,
            Some(app.clone()),
            Some(preflight.inventory_generation),
            vec![action],
        )
    }

    /// A plan to move the chosen candidates of a scan into the recovery folder.
    ///
    /// `scan` names a scan this engine made and still keeps: `UnknownScan` otherwise. Nothing
    /// the caller holds is read, so a changed or made-up scan cannot lead to a plan. Every
    /// chosen candidate must be selectable, its path must be exactly the place the
    /// exact-identifier table gives for this application, and the removal of the application
    /// must be on record.
    pub fn plan_cleanup(&self, scan: ScanId, chosen: &[CandidateId]) -> Result<Plan, EngineError> {
        self.alive()?;
        let scan = self
            .scans
            .lock()
            .map_err(|_| EngineError::Stopped)?
            .iter()
            .find(|kept| kept.id == scan)
            .cloned()
            .ok_or(EngineError::UnknownScan)?;
        if scan.root != self.root.identity() {
            return Err(EngineError::WrongRoot);
        }
        let on_record = self
            .store()?
            .removed_apps()?
            .iter()
            .any(|row| row.app == scan.app);
        if !on_record {
            return Err(EngineError::NotRemoved(NotRemoved::StillInstalled));
        }
        let mut ids: Vec<CandidateId> = chosen.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let mut actions = Vec::with_capacity(ids.len());
        for id in ids {
            let candidate = scan.find(id).ok_or(EngineError::UnknownCandidate)?;
            if !candidate.selectable() {
                return Err(EngineError::NotSelectable);
            }
            // The rule once more, from the table and not from the candidate: the one path
            // this application owns in the row the candidate names.
            let row = scan::exact_place(self, &scan.app, &candidate.path)?;
            if row.is_none() || row.map(|row| row.id) != candidate.place {
                return Err(EngineError::NotSelectable);
            }
            let expect = candidate
                .fingerprint
                .clone()
                .ok_or(EngineError::NotSelectable)?;
            actions.push(PlanAction::Quarantine {
                item: ItemId::from_u128(self.new_id()),
                path: candidate.path.clone(),
                category: candidate.category,
                class: candidate.class,
                expect,
            });
        }
        actions.sort_by(|a, b| path_of(a).cmp(&path_of(b)));
        self.seal(PlanKind::Cleanup, Some(scan.app.clone()), None, actions)
    }

    /// A plan to put items back where they were. Each must be `committed` or
    /// `needs-attention`. Whether the object in the item folder is still the one that was moved
    /// in is looked at when the plan runs.
    pub fn plan_restore(&self, items: &[ItemId]) -> Result<Plan, EngineError> {
        self.alive()?;
        let actions = self.item_actions(items, |item| {
            if !matches!(
                item.state,
                EntryState::Committed | EntryState::NeedsAttention
            ) {
                return Err(EngineError::ItemNotReady(item.state));
            }
            Ok(PlanAction::Restore {
                item: item.item,
                to: item.original.clone(),
                expect: item.fingerprint.clone(),
            })
        })?;
        self.seal(PlanKind::Restore, None, None, actions)
    }

    /// A plan to delete items for good. Each must be `committed`. When the plan runs, each
    /// object must still be exactly what was moved in, or it is skipped.
    pub fn plan_purge(&self, items: &[ItemId]) -> Result<Plan, EngineError> {
        self.alive()?;
        let actions = self.item_actions(items, |item| {
            if item.state != EntryState::Committed {
                return Err(EngineError::ItemNotReady(item.state));
            }
            Ok(PlanAction::Purge {
                item: item.item,
                expect: item.fingerprint.clone(),
                content: PurgeContent::AsRecorded,
            })
        })?;
        self.seal_freeing(PlanKind::Purge, None, None, actions)
    }

    /// A plan to delete, for good, items whose content is not what was moved in: items that
    /// are `needs-attention`, and `committed` items that were changed in the recovery folder.
    ///
    /// This is a second, separate action. Each action of the plan records what lies in the item
    /// folder now (`PurgeContent::Changed`), so the confirmation can say that the content
    /// differs and show what will be deleted, and the plan's digest covers it. When the plan
    /// runs, only exactly that is deleted. `NotChanged` for a `committed` item that is as it
    /// was moved in: [`plan_purge`](Self::plan_purge) is for that one.
    pub fn plan_purge_changed(&self, items: &[ItemId]) -> Result<Plan, EngineError> {
        self.alive()?;
        let actions = self.item_actions(items, |item| {
            if !matches!(
                item.state,
                EntryState::Committed | EntryState::NeedsAttention
            ) {
                return Err(EngineError::ItemNotReady(item.state));
            }
            let found = object_now(&self.root, &self.recovery_dir, item.item, self.limits)?;
            let as_recorded = found
                .as_ref()
                .is_some_and(|found| item.fingerprint.matches(found).is_ok());
            if item.state == EntryState::Committed && as_recorded {
                return Err(EngineError::NotChanged);
            }
            Ok(PlanAction::Purge {
                item: item.item,
                expect: item.fingerprint.clone(),
                content: PurgeContent::Changed { found },
            })
        })?;
        self.seal_freeing(PlanKind::Purge, None, None, actions)
    }

    /// The user closed the confirmation: the plan can never be started.
    pub fn discard_plan(&self, plan: PlanId) -> Result<(), EngineError> {
        match self.store()?.discard_plan(plan) {
            Ok(()) => Ok(()),
            Err(StoreError::Transition(TransitionError::Plan { from, .. })) => {
                Err(EngineError::PlanNotReady(from))
            }
            Err(e) => Err(e.into()),
        }
    }

    fn item_actions(
        &self,
        items: &[ItemId],
        make: impl Fn(&RecoveryItem) -> Result<PlanAction, EngineError>,
    ) -> Result<Vec<PlanAction>, EngineError> {
        let known: BTreeMap<ItemId, RecoveryItem> = self
            .recovery_items()?
            .into_iter()
            .map(|item| (item.item, item))
            .collect();
        let mut ids: Vec<ItemId> = items.to_vec();
        ids.sort_unstable();
        ids.dedup();
        ids.iter()
            .map(|id| make(known.get(id).ok_or(EngineError::UnknownItem)?))
            .collect()
    }

    /// Seals a plan and stores it. A plan that is not in the database cannot be run.
    fn seal(
        &self,
        kind: PlanKind,
        app: Option<AppKey>,
        inventory_generation: Option<u64>,
        actions: Vec<PlanAction>,
    ) -> Result<Plan, EngineError> {
        let now = self.now();
        let plan = Plan::seal(PlanBody {
            format: PLAN_FORMAT,
            id: PlanId::from_u128(self.new_id()),
            kind,
            created_at_ms: now,
            expires_at_ms: now.checked_add(PLAN_TTL_MS).ok_or(PlanError::BadExpiry)?,
            platform: self.adapter.platform(),
            root: self.root.identity(),
            app,
            inventory_generation,
            actions,
        })?;
        self.store()?.insert_plan(&plan)?;
        Ok(plan)
    }

    /// Seals a plan for a job that frees space: an uninstall or a purge. If the disk is too
    /// full to store the plan, the room that was kept for this is given back and the plan is
    /// sealed once more.
    fn seal_freeing(
        &self,
        kind: PlanKind,
        app: Option<AppKey>,
        inventory_generation: Option<u64>,
        actions: Vec<PlanAction>,
    ) -> Result<Plan, EngineError> {
        match self.seal(kind, app.clone(), inventory_generation, actions.clone()) {
            Err(e) if e.disk_is_full() => match self.give_reserve_back() {
                Ok(()) => self.seal(kind, app, inventory_generation, actions),
                // A job runs, here or in another process. The reserve is its to use: the
                // answer stays "disk full".
                Err(EngineError::Busy) => Err(e),
                Err(other) => Err(other),
            },
            other => other,
        }
    }

    /// Whether the stored plan is one whose job frees space.
    fn frees_space(&self, plan: PlanId) -> bool {
        self.store()
            .ok()
            .and_then(|store| store.load_plan(plan).ok().flatten())
            .is_some_and(|(plan, _)| {
                matches!(plan.body().kind, PlanKind::Uninstall | PlanKind::Purge)
            })
    }

    // ---- jobs ----

    /// Runs an uninstall plan: preflight again, the system's own uninstaller, a new inventory,
    /// and the check that the application is gone.
    ///
    /// `Ok` also when the application was not removed: read `outcome` and `removal`. `Err`
    /// means the job could not run or had to stop.
    pub fn run_uninstall(
        &self,
        plan: PlanId,
        digest: &PlanDigest,
        cancel: &CancelToken,
    ) -> Result<UninstallSummary, EngineError> {
        let result = (|| {
            let mut session = self.session()?;
            // An uninstall frees space and needs a little for its records: before the
            // system's uninstaller runs and, above all, after it, when the application is
            // gone and that must be written down. The uninstaller can run for a long time
            // and the disk can fill up meanwhile. So the reserve is not given back at the
            // start. It goes back to the disk at the first write that finds the disk full.
            session.reserve_on_demand = true;
            match session.settle() {
                Err(e) if e.disk_is_full() => {
                    session.release_reserve()?;
                    session.settle()?;
                }
                other => {
                    other?;
                }
            }
            let (sealed, job) = self.start(&session, plan, digest, true)?;
            let result = self.uninstall(&mut session, &sealed, job, cancel);
            let result = self.close(&mut session, plan, job, result);
            if !matches!(result, Err(EngineError::InjectedCrash)) {
                session.keep_reserve();
            }
            result
        })();
        self.seen(result)
    }

    /// Runs a cleanup, restore or purge plan, one action after the other. Each object is
    /// looked at again right before its action. One that changed is skipped.
    ///
    /// `cancel` is read between two actions, never inside one.
    pub fn apply(
        &self,
        plan: PlanId,
        digest: &PlanDigest,
        cancel: &CancelToken,
    ) -> Result<Summary, EngineError> {
        let result = (|| {
            let frees_space = self.frees_space(plan);
            let mut session = self.session()?;
            if frees_space {
                // Deleting for good frees space and needs a little first, for its records.
                session.release_reserve()?;
            }
            session.settle()?;
            let (sealed, job) = self.start(&session, plan, digest, false)?;
            let result = self.run_actions(&mut session, &sealed, job, cancel);
            let result = self.close(&mut session, plan, job, result);
            if frees_space && !matches!(result, Err(EngineError::InjectedCrash)) {
                session.keep_reserve();
            }
            result
        })();
        self.seen(result)
    }

    /// The one step from a ready plan to a running job. Called with the lock held.
    fn start(
        &self,
        session: &Session<'_>,
        id: PlanId,
        digest: &PlanDigest,
        uninstall: bool,
    ) -> Result<(Plan, JobId), EngineError> {
        let now = self.now();
        let (plan, state) = self
            .store()?
            .load_plan(id)?
            .ok_or(EngineError::UnknownPlan)?;
        let body = plan.body();
        if (body.kind == PlanKind::Uninstall) != uninstall {
            return Err(PlanError::WrongActionForKind.into());
        }
        if body.root != self.root.identity() || body.platform != self.adapter.platform() {
            return Err(EngineError::WrongRoot);
        }
        match state {
            PlanState::Ready => {}
            PlanState::Expired => return Err(PlanError::Expired.into()),
            other => return Err(EngineError::PlanNotReady(other)),
        }
        match plan.check_start(digest, now) {
            Ok(()) => {}
            Err(PlanError::Expired) => {
                self.store()?.expire_plans(now)?;
                return Err(PlanError::Expired.into());
            }
            Err(e) => return Err(e.into()),
        }
        let job = JobId::from_u128(self.new_id());
        session.write(|store| store.begin_plan(id, job, now))?;
        self.hit(EnginePoint::AfterPlanStarted)?;
        let row = JobRow::started(job, body.kind.into(), Some(id), now);
        session.write(|store| store.insert_job(&row))?;
        self.hit(EnginePoint::AfterJobRecorded)?;
        Ok((plan, job))
    }

    /// After a job: an error that is not a played crash closes the job as failed, as far as
    /// that is possible. What cannot be closed here is closed as interrupted the next time the
    /// lock is taken.
    fn close<T>(
        &self,
        session: &mut Session<'_>,
        plan: PlanId,
        job: JobId,
        result: Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        match result {
            Ok(value) => Ok(value),
            Err(EngineError::InjectedCrash) => Err(EngineError::InjectedCrash),
            Err(e) => {
                let now = self.now();
                let closed = session
                    .write(|store| store.finish_job_and_plan(job, plan, JobOutcome::Failed, now));
                if closed.is_err()
                    && let Ok(mut store) = self.store()
                {
                    // One of the two is closed already, or cannot be. Close what can be.
                    let _ = store.finish_job(job, JobOutcome::Failed, now);
                    let _ = store.finish_plan(plan, JobOutcome::Failed, now);
                }
                let _ = session.sync_index();
                Err(e)
            }
        }
    }

    fn finish(
        &self,
        session: &mut Session<'_>,
        plan: PlanId,
        job: JobId,
        outcome: JobOutcome,
    ) -> Result<(), EngineError> {
        session.sync_index()?;
        let now = self.now();
        // One transaction: a crash leaves both open or both closed.
        session.write(|store| store.finish_job_and_plan(job, plan, outcome, now))?;
        self.hit(EnginePoint::AfterJobFinished)?;
        Ok(())
    }

    fn set_stage(
        &self,
        session: &Session<'_>,
        job: JobId,
        stage: Stage,
    ) -> Result<(), EngineError> {
        session.write(|store| store.set_job_state(job, JobState::Running, Some(stage.as_str())))
    }

    fn uninstall(
        &self,
        session: &mut Session<'_>,
        plan: &Plan,
        job: JobId,
        cancel: &CancelToken,
    ) -> Result<UninstallSummary, EngineError> {
        let body = plan.body();
        let [PlanAction::NativeUninstall { app, version }] = body.actions.as_slice() else {
            return Err(PlanError::WrongActionForKind.into());
        };
        let tell = |stage: Stage, done: u32| {
            self.ports.observer.progress(&Progress {
                job,
                kind: JobKind::Uninstall,
                stage,
                done,
                total: 1,
            });
        };
        let mut native = None;
        let mut removal = None;
        let (result, reason) = 'run: {
            self.set_stage(session, job, Stage::Preflight)?;
            tell(Stage::Preflight, 0);
            if cancel.is_cancelled() {
                session.write(|store| {
                    store.set_job_state(
                        job,
                        JobState::CancelRequested,
                        Some(Stage::Preflight.as_str()),
                    )
                })?;
                break 'run (
                    ActionOutcome::Cancelled,
                    Some(Reason::Skip(SkipReason::Cancelled)),
                );
            }
            let preflight = match self.adapter.preflight(app) {
                Ok(preflight) => preflight,
                Err(PlatformError::NotFound) => {
                    break 'run (
                        ActionOutcome::Skipped,
                        Some(Reason::Skip(SkipReason::Missing)),
                    );
                }
                Err(e) => return Err(e.into()),
            };
            // Another version than the one the user confirmed is another application.
            if &preflight.app.version != version {
                break 'run (
                    ActionOutcome::Skipped,
                    Some(Reason::Skip(SkipReason::Stale)),
                );
            }
            if let Some(blocker) = first_blocker(&preflight) {
                break 'run (ActionOutcome::Failed, Some(Reason::Blocked(blocker)));
            }

            self.set_stage(session, job, Stage::NativeUninstall)?;
            tell(Stage::NativeUninstall, 0);
            let outcome = match self
                .adapter
                .native_uninstall(&self.permit, &preflight.app, cancel)
            {
                Ok(outcome) => outcome,
                Err(PlatformError::Blocked(blocker)) => {
                    break 'run (ActionOutcome::Failed, Some(Reason::Blocked(blocker)));
                }
                Err(e) => return Err(e.into()),
            };
            self.hit(EnginePoint::AfterNativeUninstall)?;

            // What the uninstaller said is a claim. Only a newer list of applications proves it.
            self.set_stage(session, job, Stage::Verify)?;
            tell(Stage::Verify, 0);
            let after = self.adapter.inventory()?;
            let verdict = verify_removal(app, &outcome, &after, self.now()).and_then(|proof| {
                if after.generation > preflight.inventory_generation {
                    Ok(proof)
                } else {
                    Err(NotRemoved::InventoryIncomplete)
                }
            });
            native = Some(outcome);
            match verdict {
                Ok(proof) => {
                    // The application is gone. This is the write the reserve is kept for.
                    let row = RemovedAppRow {
                        app: app.clone(),
                        name: preflight.app.name.clone(),
                        version: preflight.app.version.clone(),
                        verified_at_ms: proof.verified_at_ms(),
                        job,
                    };
                    session.write(|store| store.record_removed_app(&row))?;
                    removal = Some(proof);
                    (ActionOutcome::Done, None)
                }
                Err(NotRemoved::Cancelled) => (
                    ActionOutcome::Cancelled,
                    Some(Reason::NotRemoved(NotRemoved::Cancelled)),
                ),
                Err(why) => (ActionOutcome::Failed, Some(Reason::NotRemoved(why))),
            }
        };

        let report = ActionReport {
            index: 0,
            action: ActionKind::NativeUninstall,
            item: None,
            path: None,
            result,
            reason,
        };
        self.hit(EnginePoint::AfterAction)?;
        let row = report.row();
        session.write(|store| store.record_action(job, 0, &row))?;
        self.hit(EnginePoint::AfterActionRecorded)?;
        let outcome = match (result, reason) {
            (ActionOutcome::Done, _) => JobOutcome::Completed,
            (ActionOutcome::Cancelled, _) => JobOutcome::Cancelled,
            // Not started: the application is gone already or is not the confirmed version.
            (ActionOutcome::Skipped, _) => JobOutcome::Skipped,
            // The application may be gone or go at the next restart. It is not proven.
            (
                _,
                Some(Reason::NotRemoved(
                    NotRemoved::NeedsRestart | NotRemoved::InventoryIncomplete,
                )),
            ) => JobOutcome::Partial,
            _ => JobOutcome::Failed,
        };
        tell(Stage::Verify, 1);
        self.finish(session, body.id, job, outcome)?;
        Ok(UninstallSummary {
            job,
            plan: body.id,
            outcome,
            native,
            removal,
            reason,
        })
    }

    fn run_actions(
        &self,
        session: &mut Session<'_>,
        plan: &Plan,
        job: JobId,
        cancel: &CancelToken,
    ) -> Result<Summary, EngineError> {
        let body = plan.body();
        let stage = match body.kind {
            PlanKind::Cleanup => Stage::Quarantine,
            PlanKind::Restore => Stage::Restore,
            PlanKind::Purge => Stage::Purge,
            PlanKind::Uninstall => return Err(PlanError::WrongActionForKind.into()),
        };
        let total = u32::try_from(body.actions.len()).unwrap_or(u32::MAX);
        let tell = |done: u32| {
            self.ports.observer.progress(&Progress {
                job,
                kind: body.kind.into(),
                stage,
                done,
                total,
            });
        };
        self.set_stage(session, job, stage)?;

        // A cleanup is only for an application that is still gone and whose identifier nobody
        // else has. Otherwise every action is skipped.
        let blanket = match (&body.app, body.kind) {
            (Some(app), PlanKind::Cleanup) => self.why_not_clean(app)?,
            _ => None,
        };
        let known: BTreeMap<ItemId, RecoveryItem> = session
            .recovery
            .items()?
            .into_iter()
            .map(|item| (item.item, item))
            .collect();

        let mut reports: Vec<ActionReport> = Vec::with_capacity(body.actions.len());
        let mut cancelled = false;
        for (index, action) in (0u32..).zip(&body.actions) {
            tell(index);
            // The only place where a cancel request is read: between two actions.
            if !cancelled && cancel.is_cancelled() {
                cancelled = true;
                self.store()?.set_job_state(
                    job,
                    JobState::CancelRequested,
                    Some(stage.as_str()),
                )?;
            }
            let (result, reason) = if cancelled {
                (
                    ActionOutcome::Cancelled,
                    Some(Reason::Skip(SkipReason::Cancelled)),
                )
            } else if let Some(reason) = blanket {
                (ActionOutcome::Skipped, Some(reason))
            } else {
                self.act(session, plan, job, action, &known)?
            };
            let report = ActionReport {
                index,
                action: ActionKind::from(action),
                item: item_of(action),
                path: path_of(action).cloned(),
                result,
                reason,
            };
            // The journal has the action. The database follows.
            self.hit(EnginePoint::AfterAction)?;
            self.store()?.record_action(job, index, &report.row())?;
            self.hit(EnginePoint::AfterActionRecorded)?;
            reports.push(report);
        }
        tell(total);

        let done_actions = || {
            reports
                .iter()
                .zip(&body.actions)
                .filter(|(report, _)| report.result == ActionOutcome::Done)
        };
        let done = u32::try_from(done_actions().count()).unwrap_or(u32::MAX);
        let bytes = done_actions()
            .map(|(_, action)| bytes_of(action))
            .fold(0u64, u64::saturating_add);
        let outcome = if done == total {
            JobOutcome::Completed
        } else if cancelled {
            JobOutcome::Cancelled
        } else if done == 0 {
            // Skipped is not failed: nothing went wrong, and each action has its reason.
            if reports
                .iter()
                .all(|report| report.result == ActionOutcome::Skipped)
            {
                JobOutcome::Skipped
            } else {
                JobOutcome::Failed
            }
        } else {
            JobOutcome::Partial
        };
        let needs_attention = session
            .recovery
            .items()?
            .into_iter()
            .filter(|item| item.state == EntryState::NeedsAttention)
            .map(|item| item.item)
            .collect();
        self.finish(session, body.id, job, outcome)?;
        Ok(Summary {
            job,
            plan: body.id,
            kind: body.kind,
            outcome,
            actions: reports,
            done,
            bytes,
            needs_attention,
        })
    }

    /// One action. `Err` stops the job. An object that cannot be handled is not an error.
    fn act(
        &self,
        session: &mut Session<'_>,
        plan: &Plan,
        job: JobId,
        action: &PlanAction,
        known: &BTreeMap<ItemId, RecoveryItem>,
    ) -> Result<(ActionOutcome, Option<Reason>), EngineError> {
        let skipped = |reason: SkipReason| (ActionOutcome::Skipped, Some(Reason::Skip(reason)));
        let body = plan.body();
        let (outcome, done_state) = match action {
            PlanAction::NativeUninstall { .. } => {
                return Err(PlanError::WrongActionForKind.into());
            }
            PlanAction::Quarantine {
                item,
                path,
                category,
                class,
                expect,
            } => {
                let app = body.app.clone().ok_or(PlanError::WrongActionForKind)?;
                // The exact-identifier rule again, right before the move: the path must be the
                // one place the table gives this application, and of the plan's category.
                // `plan_cleanup` makes no other plan. This is the second check.
                match scan::exact_place(self, &app, path)? {
                    Some(row) if row.category == *category => {}
                    Some(_) | None => return Ok(skipped(SkipReason::Unsupported)),
                }
                // The engine's own folder, whatever it is called, is never moved.
                match self.root.identities_on_path(path) {
                    Ok(on_path) if on_path.contains(&self.data_identity) => {
                        return Ok(skipped(SkipReason::InsideRecovery));
                    }
                    // Gone, or a link on the way: the recovery folder names the reason.
                    Ok(_) | Err(_) => {}
                }
                let request = QuarantineRequest {
                    item: *item,
                    job,
                    plan: body.id,
                    plan_digest: plan.digest().clone(),
                    app,
                    path: path.clone(),
                    category: *category,
                    class: *class,
                    expect: expect.clone(),
                };
                (
                    session.recovery.quarantine(&self.permit, &request)?,
                    EntryState::Committed,
                )
            }
            PlanAction::Restore { item, to, expect } => {
                match session.recovery.state(*item) {
                    Some(EntryState::Committed | EntryState::NeedsAttention) => {}
                    Some(_) => return Ok(skipped(SkipReason::Stale)),
                    None => return Ok(skipped(SkipReason::Missing)),
                }
                // The plan must describe the item as the journal has it.
                let same = known
                    .get(item)
                    .is_some_and(|now| &now.original == to && &now.fingerprint == expect);
                if !same {
                    return Ok(skipped(SkipReason::Stale));
                }
                (
                    session.recovery.restore(&self.permit, *item, job)?,
                    EntryState::Restored,
                )
            }
            PlanAction::Purge {
                item,
                expect,
                content,
            } => {
                match (session.recovery.state(*item), content) {
                    (Some(EntryState::Committed), _)
                    | (Some(EntryState::NeedsAttention), PurgeContent::Changed { .. }) => {}
                    (Some(_), _) => return Ok(skipped(SkipReason::Stale)),
                    (None, _) => return Ok(skipped(SkipReason::Missing)),
                }
                if !known
                    .get(item)
                    .is_some_and(|now| &now.fingerprint == expect)
                {
                    return Ok(skipped(SkipReason::Stale));
                }
                (
                    // The recovery folder looks at the object itself and deletes only what
                    // the plan says the user confirmed.
                    session.recovery.purge(&self.permit, *item, job, content)?,
                    EntryState::Purged,
                )
            }
        };
        Ok(match outcome {
            ItemOutcome::Done(item) if item.state == done_state => (ActionOutcome::Done, None),
            ItemOutcome::Done(_) => (ActionOutcome::Failed, Some(Reason::NeedsAttention)),
            // Back at its place, and the user is told that it is not what was moved in.
            ItemOutcome::RestoredChanged(_) => {
                (ActionOutcome::Done, Some(Reason::ChangedInRecovery))
            }
            ItemOutcome::Skipped(reason) => skipped(reason),
            ItemOutcome::RolledBack(reason) => {
                (ActionOutcome::RolledBack, Some(Reason::Skip(reason)))
            }
        })
    }

    /// Why a cleanup for `app` may not run now. `None` when it may.
    fn why_not_clean(&self, app: &AppKey) -> Result<Option<Reason>, EngineError> {
        let inventory = self.adapter.inventory()?;
        if inventory.find(app).is_some() {
            return Ok(Some(Reason::NotRemoved(NotRemoved::StillInstalled)));
        }
        if !inventory.complete {
            return Ok(Some(Reason::NotRemoved(NotRemoved::InventoryIncomplete)));
        }
        let installed: Vec<AppId> = inventory.apps.into_iter().map(|a| a.key.id).collect();
        if other_owner(&app.id, &installed).is_some() {
            return Ok(Some(Reason::Skip(SkipReason::Stale)));
        }
        // A copy the list does not read (see `scan`). Asked again right before a move: it may
        // have appeared since the review.
        if !matches!(self.adapter.known_elsewhere(app), Ok(false)) {
            return Ok(Some(Reason::Skip(SkipReason::Stale)));
        }
        Ok(None)
    }

    // ---- inside ----

    /// The lock of this process and the lock file, both without waiting.
    fn locks(&self) -> Result<(LockGuard<'_>, MutexGuard<'_, ()>), EngineError> {
        self.alive()?;
        let running = match self.running.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::WouldBlock) => return Err(EngineError::Busy),
            Err(TryLockError::Poisoned(_)) => return Err(EngineError::Stopped),
        };
        let lock = self.lock.try_acquire()?;
        Ok((lock, running))
    }

    /// Gives the room of the reserve back to the disk, with the lock held. `Busy` when a job
    /// runs in this process or in another: the reserve is then left where it is. It belongs
    /// to all engines on this data folder, so only the one that holds the lock may take it.
    fn give_reserve_back(&self) -> Result<(), EngineError> {
        let _held = self.locks()?;
        spidercleaner_recovery::release_reserve(&self.root, &self.permit, &self.recovery_dir)?;
        Ok(())
    }

    fn session(&self) -> Result<Session<'_>, EngineError> {
        let (lock, running) = self.locks()?;
        self.open_session(lock, running)
    }

    fn open_session<'a>(
        &'a self,
        lock: LockGuard<'a>,
        running: MutexGuard<'a, ()>,
    ) -> Result<Session<'a>, EngineError> {
        let mut recovery = Recovery::open(
            Arc::clone(&self.root),
            &self.permit,
            &self.recovery_dir,
            Arc::clone(&self.ports.clock),
            Arc::clone(&self.ports.recovery_failpoints),
        )?;
        recovery.set_tree_limits(self.limits);
        Ok(Session {
            engine: self,
            recovery,
            reserve_on_demand: false,
            _lock: lock,
            _running: running,
        })
    }

    pub(crate) fn store(&self) -> Result<MutexGuard<'_, Store>, EngineError> {
        self.store.lock().map_err(|_| EngineError::Stopped)
    }

    pub(crate) fn now(&self) -> u64 {
        self.ports.clock.now_unix_ms()
    }

    pub(crate) fn new_id(&self) -> u128 {
        self.ports.ids.next_u128()
    }

    fn alive(&self) -> Result<(), EngineError> {
        if self.stopped.load(Ordering::SeqCst) {
            Err(EngineError::Stopped)
        } else {
            Ok(())
        }
    }

    fn hit(&self, point: EnginePoint) -> Result<(), EngineError> {
        self.ports
            .failpoints
            .hit(point)
            .map_err(|_| EngineError::InjectedCrash)
    }

    /// After a played crash this engine does nothing more, like a process that died.
    fn seen<T>(&self, result: Result<T, EngineError>) -> Result<T, EngineError> {
        if matches!(result, Err(EngineError::InjectedCrash)) {
            self.stopped.store(true, Ordering::SeqCst);
        }
        result
    }
}

/// Opens the database at a start. On a disk without a free byte the room that was kept for
/// this is given back and the database is opened once more.
///
/// The reserve is given back only while the lock is held. When another engine holds the
/// lock, a job runs there: the reserve is left alone, so that a second start on a full disk
/// cannot take it from the running one, and the second try answers "disk full" by itself.
fn open_store(
    root: &FsRoot,
    permit: &MutationPermit,
    lock: &EngineLock,
    recovery_dir: &RelPath,
    mut open: impl FnMut() -> Result<Store, StoreError>,
) -> Result<Store, EngineError> {
    match open() {
        Err(StoreError::Full) => {
            match lock.try_acquire() {
                Ok(_held) => {
                    spidercleaner_recovery::release_reserve(root, permit, recovery_dir)?;
                }
                Err(EngineError::Busy) => {}
                Err(e) => return Err(e),
            }
            Ok(open()?)
        }
        other => Ok(other?),
    }
}

impl Session<'_> {
    /// Keeps a little room for the next job that frees space. Best effort: a disk that has no
    /// room for it now gets it after the next start with more space. An engine that a played
    /// crash stopped writes nothing more.
    fn keep_reserve(&self) {
        if self.engine.alive().is_ok() {
            let _ = self.recovery.keep_reserve(&self.engine.permit);
        }
    }

    fn release_reserve(&self) -> Result<(), EngineError> {
        self.recovery.release_reserve(&self.engine.permit)?;
        Ok(())
    }

    /// One write to the database in a job. In an uninstall (`reserve_on_demand`) a write
    /// that finds the disk full gives the reserve back to the disk and is tried once more.
    /// The lock is held, so the reserve is this job's to use. A write that fails is rolled
    /// back by the database, so the second try starts from the same state.
    ///
    /// Why not at the start of the job, as a purge does it: the system's uninstaller runs in
    /// between, for any length of time, and writes what it likes. If the disk fills up
    /// meanwhile, the room must still be there afterwards, for the record that the
    /// application is gone.
    fn write<T>(
        &self,
        mut write: impl FnMut(&mut Store) -> Result<T, StoreError>,
    ) -> Result<T, EngineError> {
        let first = write(&mut *self.engine.store()?);
        match first {
            Err(StoreError::Full) if self.reserve_on_demand => {
                self.release_reserve()?;
                Ok(write(&mut *self.engine.store()?)?)
            }
            other => Ok(other?),
        }
    }

    /// Brings what an earlier process left to a known state. The lock is held, so every job
    /// that is not finished in the database belongs to a process that died.
    fn settle(&mut self) -> Result<StartupReport, EngineError> {
        let engine = self.engine;
        let now = engine.now();
        let dead_jobs = engine.store()?.unfinished_jobs()?;
        let dead_plans = engine.store()?.plans_in_state(PlanState::Executing)?;

        // The journal first: it is the truth. Each decision is made from what is on the disk.
        let report = self.recovery.reconcile(&engine.permit)?;
        // An item folder with its manifest and its object as the manifest says, but unknown to
        // the journal: the journal was lost. It is taken back. Anything else stays an orphan.
        let mut adopted = Vec::new();
        let mut orphans = Vec::new();
        for name in report.orphans {
            let item = name.parse::<ItemId>().ok();
            let unknown = item.filter(|item| self.recovery.state(*item).is_none());
            match unknown.map(|item| (item, self.recovery.adopt_orphan(&engine.permit, item))) {
                Some((item, Ok(_))) => adopted.push(item),
                Some((_, Err(RecoveryError::UnknownItem | RecoveryError::WrongState { .. })))
                | None => orphans.push(name),
                Some((_, Err(e))) => return Err(e.into()),
            }
        }
        let needs_attention = self
            .recovery
            .items()?
            .into_iter()
            .filter(|item| item.state == EntryState::NeedsAttention)
            .map(|item| item.item)
            .collect();

        let found_work = !dead_jobs.is_empty()
            || !dead_plans.is_empty()
            || !report.changed.is_empty()
            || !adopted.is_empty();
        {
            let mut store = engine.store()?;
            for job in &dead_jobs {
                store.finish_job(job.id, JobOutcome::Interrupted, now)?;
            }
            for plan in &dead_plans {
                store.finish_plan(*plan, JobOutcome::Interrupted, now)?;
            }
            if found_work {
                // The history says that something was put right, and when.
                let job = JobId::from_u128(engine.new_id());
                store.insert_job(&JobRow::started(job, JobKind::Reconcile, None, now))?;
                store.finish_job(job, JobOutcome::Completed, now)?;
            }
        }
        let expired_plans = engine.store()?.expire_plans(now)?;
        let index_rebuilt = self.sync_index()?;
        Ok(StartupReport {
            read_only: false,
            interrupted_jobs: dead_jobs.iter().map(|job| job.id).collect(),
            interrupted_plans: dead_plans,
            changed: report.changed,
            needs_attention,
            orphans,
            adopted,
            expired_plans,
            index_rebuilt,
            journal_damaged: None,
            journal_rebuilt: None,
        })
    }

    /// Makes the index in the database say what the journal says. Returns whether it differed.
    fn sync_index(&mut self) -> Result<bool, EngineError> {
        let mut rows: Vec<RecoveryItemRow> = self.recovery.items()?.iter().map(index_row).collect();
        rows.sort_by_key(|row| row.item);
        let mut stored = self.engine.store()?.recovery_items()?;
        stored.sort_by_key(|row| row.item);
        if stored == rows {
            return Ok(false);
        }
        self.write(|store| store.replace_recovery_index(&rows))?;
        Ok(true)
    }
}

fn index_row(item: &RecoveryItem) -> RecoveryItemRow {
    let (bytes, entries) = size_of(&item.fingerprint);
    RecoveryItemRow {
        item: item.item,
        state: item.state.as_str().to_owned(),
        app: item.app.clone(),
        category: item.category,
        original: item.original.clone(),
        bytes,
        entries,
        quarantined_at_ms: item.quarantined_at_ms,
        plan: item.plan,
    }
}

/// Bytes and number of entries of an object. A file is one entry.
fn size_of(fingerprint: &Fingerprint) -> (u64, u64) {
    match &fingerprint.tree {
        Some(tree) => (tree.bytes, tree.entries),
        None => (fingerprint.size, 1),
    }
}

fn bytes_of(action: &PlanAction) -> u64 {
    match action {
        PlanAction::NativeUninstall { .. } => 0,
        PlanAction::Quarantine { expect, .. }
        | PlanAction::Restore { expect, .. }
        | PlanAction::Purge { expect, .. } => size_of(expect).0,
    }
}

fn path_of(action: &PlanAction) -> Option<&RelPath> {
    match action {
        PlanAction::Quarantine { path, .. } => Some(path),
        PlanAction::Restore { to, .. } => Some(to),
        PlanAction::NativeUninstall { .. } | PlanAction::Purge { .. } => None,
    }
}

fn item_of(action: &PlanAction) -> Option<ItemId> {
    match action {
        PlanAction::NativeUninstall { .. } => None,
        PlanAction::Quarantine { item, .. }
        | PlanAction::Restore { item, .. }
        | PlanAction::Purge { item, .. } => Some(*item),
    }
}

fn first_blocker(
    preflight: &spidercleaner_core::Preflight,
) -> Option<spidercleaner_core::BlockReason> {
    preflight
        .blockers
        .first()
        .or(preflight.app.blockers.first())
        .copied()
}

#[cfg(all(test, any(unix, windows)))]
mod tests;
