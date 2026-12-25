//! The open database and everything that reads or writes it.

use crate::error::StoreError;
use crate::migrate::{APPLICATION_ID, MIGRATIONS, SCHEMA_VERSION, migrate, user_version};
use crate::rows::{
    ActionKind, ActionOutcome, ActionRow, JobKind, JobRow, PlanStatus, RecoveryItemRow,
    RemovedAppRow,
};
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use spidercleaner_core::{
    AppId, AppKey, ItemId, JobEvent, JobId, JobOutcome, JobState, Plan, PlanDigest, PlanError,
    PlanEvent, PlanId, PlanState, RelPath, TransitionError,
};
use std::path::Path;
use std::str::FromStr;
use std::time::{Duration, Instant};

/// How long a connection waits for another one before it gives `StoreError::Busy`.
pub const BUSY_TIMEOUT_MS: u64 = 5000;

/// One connection to the index. Writing takes `&mut self`, and every write that reads first
/// runs in a write transaction, so two processes cannot both act on the same old state.
#[derive(Debug)]
pub struct Store {
    conn: Connection,
    created_now: bool,
}

impl Store {
    /// Opens the database file and brings it to the current schema.
    ///
    /// A file that is not there is created empty (on macOS and Linux readable by the user
    /// only); its folder must exist. The last part of the path may not be a link. Links in
    /// the path of the folder are resolved first: SQLite itself refuses a link anywhere in the
    /// path, and on macOS every temporary folder lies behind one (`/var`). A database of
    /// a newer program (`SchemaTooNew`), a damaged one (`NotADatabase`, `Corrupt`) and one that
    /// is not ours (`NotOurDatabase`) are not changed.
    pub fn open(path: &Path) -> Result<Store, StoreError> {
        let path = &in_resolved_folder(path)?;
        create_private_file(path)?;
        let flags = open_flags()
            | OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        let conn = Connection::open_with_flags(path, flags)?;
        Self::prepare(conn, true)
    }

    /// A database that lives in memory and is gone when the store is dropped. For tests.
    pub fn open_in_memory() -> Result<Store, StoreError> {
        Self::prepare(Connection::open_in_memory()?, false)
    }

    fn prepare(mut conn: Connection, on_disk: bool) -> Result<Store, StoreError> {
        conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))?;
        // When two processes open a new database at the same moment, SQLite can answer "busy"
        // at once, without waiting: both hold a read lock and want more. Every step of the
        // set-up can be done again, so it is tried again until the timeout has passed.
        let deadline = Instant::now() + Duration::from_millis(BUSY_TIMEOUT_MS);
        let created_now = loop {
            match Self::set_up(&mut conn, on_disk) {
                Err(StoreError::Busy) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                other => break other?,
            }
        };
        Ok(Store { conn, created_now })
    }

    /// Checks whose database it is, sets the connection up and runs the migrations. Returns
    /// whether it found the database empty.
    fn set_up(conn: &mut Connection, on_disk: bool) -> Result<bool, StoreError> {
        // Look before changing anything. One read transaction, so the three answers belong to
        // the same moment even while another process creates the schema.
        let (found, application_id, objects) = {
            let tx = conn.transaction()?;
            let found = user_version(&tx)?;
            let application_id: i64 =
                tx.pragma_query_value(None, "application_id", |row| row.get(0))?;
            let objects: i64 =
                tx.query_row("SELECT count(*) FROM sqlite_master", [], |row| row.get(0))?;
            tx.commit()?;
            (found, application_id, objects)
        };
        if found > SCHEMA_VERSION {
            return Err(StoreError::SchemaTooNew {
                found,
                supported: SCHEMA_VERSION,
            });
        }
        let ours = if found == 0 {
            application_id == 0 && objects == 0
        } else {
            application_id == i64::from(APPLICATION_ID)
        };
        if !ours {
            return Err(StoreError::NotOurDatabase);
        }

        if on_disk {
            // Setting the mode answers with the mode in use. A file system that cannot do WAL
            // keeps the rollback journal, which is as safe and only slower.
            let _mode: String =
                conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        }
        conn.pragma_update(None, "synchronous", "FULL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let foreign_keys: i64 = conn.pragma_query_value(None, "foreign_keys", |row| row.get(0))?;
        if foreign_keys != 1 {
            return Err(StoreError::Sqlite {
                code: None,
                message: "this SQLite has no foreign keys".to_owned(),
            });
        }

        if found > 0 {
            let answer: String = conn.query_row("PRAGMA quick_check", [], |row| row.get(0))?;
            if answer != "ok" {
                return Err(StoreError::Corrupt { detail: answer });
            }
        }

        migrate(conn, MIGRATIONS)?;
        Ok(found == 0)
    }

    /// The schema version of the open database.
    pub fn schema_version(&self) -> Result<u32, StoreError> {
        user_version(&self.conn)
    }

    /// True when this `open` found an empty database and created the schema. The index of the
    /// recovery folder is then empty and must be built from the journal and the manifests.
    pub fn created_now(&self) -> bool {
        self.created_now
    }

    // ---- plans ----

    /// Stores a new plan as `ready`. A plan with the same ID is never replaced
    /// (`Constraint(Duplicate)`).
    pub fn insert_plan(&mut self, plan: &Plan) -> Result<(), StoreError> {
        let body = plan.body();
        self.conn.execute(
            "INSERT INTO plan (id, kind, digest, canonical, state, created_at_ms, expires_at_ms) \
             VALUES (?1, ?2, ?3, ?4, 'ready', ?5, ?6)",
            params![
                body.id.to_string(),
                body.kind.as_str(),
                plan.digest().as_str(),
                plan.canonical_bytes(),
                to_db(body.created_at_ms, "created_at_ms")?,
                to_db(body.expires_at_ms, "expires_at_ms")?,
            ],
        )?;
        Ok(())
    }

    /// Reads a plan back through `Plan::from_stored`, so changed bytes or a changed digest are
    /// refused (`StoreError::Plan`). `None` when there is no such plan.
    pub fn load_plan(&self, id: PlanId) -> Result<Option<(Plan, PlanState)>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT kind, digest, canonical, state FROM plan WHERE id = ?1",
                params![id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Vec<u8>>(2)?,
                        row.get::<_, String>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((kind, digest, canonical, state)) = row else {
            return Ok(None);
        };
        let digest = PlanDigest::from_str(&digest).map_err(|_| bad("plan", "digest"))?;
        let plan = Plan::from_stored(&canonical, &digest)?;
        // The columns beside the bytes must say the same as the bytes.
        if plan.body().id != id {
            return Err(bad("plan", "id"));
        }
        if plan.body().kind.as_str() != kind {
            return Err(bad("plan", "kind"));
        }
        let state = PlanState::parse(&state).ok_or(bad("plan", "state"))?;
        Ok(Some((plan, state)))
    }

    /// State, outcome and times of a plan. `None` when there is no such plan.
    pub fn plan_status(&self, id: PlanId) -> Result<Option<PlanStatus>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT state, outcome, started_at_ms, finished_at_ms, job_id FROM plan WHERE id = ?1",
                params![id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, Option<String>>(1)?,
                        row.get::<_, Option<i64>>(2)?,
                        row.get::<_, Option<i64>>(3)?,
                        row.get::<_, Option<String>>(4)?,
                    ))
                },
            )
            .optional()?;
        let Some((state, outcome, started, finished, job)) = row else {
            return Ok(None);
        };
        Ok(Some(PlanStatus {
            state: PlanState::parse(&state).ok_or(bad("plan", "state"))?,
            outcome: outcome
                .map(|text| JobOutcome::parse(&text).ok_or(bad("plan", "outcome")))
                .transpose()?,
            started_at_ms: started
                .map(|v| from_db(v, "plan", "started_at_ms"))
                .transpose()?,
            finished_at_ms: finished
                .map(|v| from_db(v, "plan", "finished_at_ms"))
                .transpose()?,
            job: job
                .map(|text| parse_id::<JobId>(&text, "plan", "job_id"))
                .transpose()?,
        }))
    }

    /// The IDs of all plans in `state`, oldest first. The start-up sweep uses it to find plans
    /// that were executing when the process died.
    pub fn plans_in_state(&self, state: PlanState) -> Result<Vec<PlanId>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT id FROM plan WHERE state = ?1 ORDER BY created_at_ms, id")?;
        let rows = statement.query_map(params![state.as_str()], |row| row.get::<_, String>(0))?;
        let mut ids = Vec::new();
        for row in rows {
            ids.push(parse_id::<PlanId>(&row?, "plan", "id")?);
        }
        Ok(ids)
    }

    /// The one step from `ready` to `executing`. It succeeds once per plan, whoever asks and
    /// from however many connections.
    ///
    /// Errors: `UnknownPlan`; `PlanNotReady` with the state the plan has; a plan that is ready
    /// but past its time is set to `expired` here and reported as `PlanNotReady { Expired }`;
    /// `Plan(ClockWentBack)` when `now_ms` is before the plan was made (the plan stays ready).
    /// The caller checks the digest with `Plan::check_start` before it calls this.
    pub fn begin_plan(&mut self, id: PlanId, job: JobId, now_ms: u64) -> Result<(), StoreError> {
        let now = to_db(now_ms, "now_ms")?;
        let key = id.to_string();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let started = tx.execute(
            "UPDATE plan SET state = 'executing', started_at_ms = ?2, job_id = ?3 \
             WHERE id = ?1 AND state = 'ready' AND created_at_ms <= ?2 AND expires_at_ms > ?2",
            params![key, now, job.to_string()],
        )?;
        if started == 1 {
            tx.commit()?;
            return Ok(());
        }
        let row = tx
            .query_row(
                "SELECT state, created_at_ms FROM plan WHERE id = ?1",
                params![key],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?;
        let Some((state, created)) = row else {
            return Err(StoreError::UnknownPlan);
        };
        let state = PlanState::parse(&state).ok_or(bad("plan", "state"))?;
        if state != PlanState::Ready {
            return Err(StoreError::PlanNotReady { state });
        }
        if now < created {
            return Err(StoreError::Plan(PlanError::ClockWentBack));
        }
        // Ready, not started, not too early: it is too late.
        let expired = state.next(PlanEvent::Expire)?;
        tx.execute(
            "UPDATE plan SET state = ?2 WHERE id = ?1 AND state = 'ready'",
            params![key, expired.as_str()],
        )?;
        tx.commit()?;
        Err(StoreError::PlanNotReady { state: expired })
    }

    /// Closes an executing plan with the outcome of its job.
    pub fn finish_plan(
        &mut self,
        id: PlanId,
        outcome: JobOutcome,
        now_ms: u64,
    ) -> Result<(), StoreError> {
        let now = to_db(now_ms, "now_ms")?;
        let key = id.to_string();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let next = plan_state(&tx, &key)?.next(PlanEvent::Finish)?;
        tx.execute(
            "UPDATE plan SET state = ?2, outcome = ?3, finished_at_ms = ?4 WHERE id = ?1",
            params![key, next.as_str(), outcome.as_str(), now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The user closed the confirmation: a ready plan can never be started again.
    pub fn discard_plan(&mut self, id: PlanId) -> Result<(), StoreError> {
        let key = id.to_string();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let next = plan_state(&tx, &key)?.next(PlanEvent::Discard)?;
        tx.execute(
            "UPDATE plan SET state = ?2 WHERE id = ?1",
            params![key, next.as_str()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Sets every ready plan whose time has passed to `expired` and says how many. An executing
    /// plan never expires.
    pub fn expire_plans(&mut self, now_ms: u64) -> Result<u32, StoreError> {
        let now = to_db(now_ms, "now_ms")?;
        let changed = self.conn.execute(
            "UPDATE plan SET state = 'expired' WHERE state = 'ready' AND expires_at_ms <= ?1",
            params![now],
        )?;
        Ok(u32::try_from(changed).unwrap_or(u32::MAX))
    }

    // ---- jobs ----

    /// Stores a job that starts now: running, no outcome, no end time (`JobRow::started`).
    /// Anything else is `InvalidInput`. A job with a plan needs that plan in the database.
    pub fn insert_job(&mut self, job: &JobRow) -> Result<(), StoreError> {
        if job.state != JobState::Running || job.outcome.is_some() || job.finished_at_ms.is_some() {
            return Err(StoreError::InvalidInput {
                what: "a new job must be running and have no outcome",
            });
        }
        self.conn.execute(
            "INSERT INTO job (id, kind, plan_id, state, stage, started_at_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                job.id.to_string(),
                job.kind.as_str(),
                job.plan.map(|plan| plan.to_string()),
                job.state.as_str(),
                job.stage,
                to_db(job.started_at_ms, "started_at_ms")?,
            ],
        )?;
        Ok(())
    }

    /// Changes the stage of a job, and its state from running to cancel-requested. The same
    /// state again only changes the stage. `Finished` is refused here: `finish_job` sets it,
    /// together with the outcome.
    pub fn set_job_state(
        &mut self,
        id: JobId,
        state: JobState,
        stage: Option<&str>,
    ) -> Result<(), StoreError> {
        if state == JobState::Finished {
            return Err(StoreError::InvalidInput {
                what: "a job is finished with finish_job, which also takes the outcome",
            });
        }
        let key = id.to_string();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current = job_state(&tx, &key)?;
        let refused = StoreError::Transition(TransitionError::Job {
            from: current,
            event: JobEvent::RequestCancel,
        });
        // `state` is running or cancel-requested here. A finished job is neither, and its table
        // has no next step, so it never changes. Nothing leads back to running either.
        if state != current && current.next(JobEvent::RequestCancel) != Ok(state) {
            return Err(refused);
        }
        tx.execute(
            "UPDATE job SET state = ?2, stage = ?3 WHERE id = ?1",
            params![key, state.as_str(), stage],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Closes a job with its outcome. A finished job cannot be finished again.
    pub fn finish_job(
        &mut self,
        id: JobId,
        outcome: JobOutcome,
        now_ms: u64,
    ) -> Result<(), StoreError> {
        let now = to_db(now_ms, "now_ms")?;
        let key = id.to_string();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let next = job_state(&tx, &key)?.next(JobEvent::Finish)?;
        tx.execute(
            "UPDATE job SET state = ?2, outcome = ?3, finished_at_ms = ?4 WHERE id = ?1",
            params![key, next.as_str(), outcome.as_str(), now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Closes a job and the plan it ran, with the same outcome, in one transaction. Either both
    /// are closed or neither is: after a crash the history never says that a job completed
    /// while its plan still counts as interrupted.
    pub fn finish_job_and_plan(
        &mut self,
        job: JobId,
        plan: PlanId,
        outcome: JobOutcome,
        now_ms: u64,
    ) -> Result<(), StoreError> {
        let now = to_db(now_ms, "now_ms")?;
        let (job_key, plan_key) = (job.to_string(), plan.to_string());
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let job_next = job_state(&tx, &job_key)?.next(JobEvent::Finish)?;
        let plan_next = plan_state(&tx, &plan_key)?.next(PlanEvent::Finish)?;
        tx.execute(
            "UPDATE job SET state = ?2, outcome = ?3, finished_at_ms = ?4 WHERE id = ?1",
            params![job_key, job_next.as_str(), outcome.as_str(), now],
        )?;
        tx.execute(
            "UPDATE plan SET state = ?2, outcome = ?3, finished_at_ms = ?4 WHERE id = ?1",
            params![plan_key, plan_next.as_str(), outcome.as_str(), now],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// One job. `None` when there is no such job.
    pub fn job(&self, id: JobId) -> Result<Option<JobRow>, StoreError> {
        let mut statement = self.conn.prepare(&format!("{JOB_SELECT} WHERE id = ?1"))?;
        let mut rows = statement.query(params![id.to_string()])?;
        match rows.next()? {
            Some(row) => Ok(Some(read_job(row)?)),
            None => Ok(None),
        }
    }

    /// Every job that is not finished, oldest first. At start these are the jobs of a process
    /// that died.
    pub fn unfinished_jobs(&self) -> Result<Vec<JobRow>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "{JOB_SELECT} WHERE state <> 'finished' ORDER BY started_at_ms, id"
        ))?;
        let mut rows = statement.query([])?;
        let mut jobs = Vec::new();
        while let Some(row) = rows.next()? {
            jobs.push(read_job(row)?);
        }
        Ok(jobs)
    }

    /// The newest jobs, newest first, at most `limit`. This is the history.
    pub fn recent_jobs(&self, limit: u32) -> Result<Vec<JobRow>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "{JOB_SELECT} ORDER BY started_at_ms DESC, rowid DESC LIMIT ?1"
        ))?;
        let mut rows = statement.query(params![i64::from(limit)])?;
        let mut jobs = Vec::new();
        while let Some(row) = rows.next()? {
            jobs.push(read_job(row)?);
        }
        Ok(jobs)
    }

    // ---- results of actions ----

    /// Stores the result of action number `idx` of a job. A result is written once: the same
    /// number again is `Constraint(Duplicate)`, an unknown job `Constraint(ForeignKey)`.
    pub fn record_action(
        &mut self,
        job: JobId,
        idx: u32,
        row: &ActionRow,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO action_result (job_id, idx, action, result, reason, item_id) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                job.to_string(),
                i64::from(idx),
                row.action.as_str(),
                row.result.as_str(),
                row.reason,
                row.item.map(|item| item.to_string()),
            ],
        )?;
        Ok(())
    }

    /// The results of a job in the order of its actions.
    pub fn action_results(&self, job: JobId) -> Result<Vec<(u32, ActionRow)>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT idx, action, result, reason, item_id FROM action_result \
             WHERE job_id = ?1 ORDER BY idx",
        )?;
        let mut rows = statement.query(params![job.to_string()])?;
        let mut results = Vec::new();
        while let Some(row) = rows.next()? {
            let idx: i64 = row.get(0)?;
            let action: String = row.get(1)?;
            let result: String = row.get(2)?;
            let item: Option<String> = row.get(4)?;
            results.push((
                u32::try_from(idx).map_err(|_| bad("action_result", "idx"))?,
                ActionRow {
                    action: ActionKind::parse(&action).ok_or(bad("action_result", "action"))?,
                    result: ActionOutcome::parse(&result).ok_or(bad("action_result", "result"))?,
                    reason: row.get(3)?,
                    item: item
                        .map(|text| parse_id::<ItemId>(&text, "action_result", "item_id"))
                        .transpose()?,
                },
            ));
        }
        Ok(results)
    }

    // ---- the index of the recovery folder ----

    /// Replaces the whole list of recovery items in one transaction. If anything fails, the
    /// old list stays as it was.
    pub fn replace_recovery_index(&mut self, items: &[RecoveryItemRow]) -> Result<(), StoreError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM recovery_item", [])?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO recovery_item (item_id, state, app_source, app_scope, app_id, \
                 category, original_path, bytes, entries, quarantined_at_ms, plan_id) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            )?;
            for item in items {
                if item.state.is_empty() {
                    return Err(StoreError::InvalidInput {
                        what: "a recovery item needs a state",
                    });
                }
                insert.execute(params![
                    item.item.to_string(),
                    item.state,
                    to_text(&item.app.source, "app_source")?,
                    to_text(&item.app.scope, "app_scope")?,
                    item.app.id.as_str(),
                    to_text(&item.category, "category")?,
                    item.original.to_string(),
                    to_db(item.bytes, "bytes")?,
                    to_db(item.entries, "entries")?,
                    to_db(item.quarantined_at_ms, "quarantined_at_ms")?,
                    item.plan.to_string(),
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The list of recovery items, oldest first.
    pub fn recovery_items(&self) -> Result<Vec<RecoveryItemRow>, StoreError> {
        const T: &str = "recovery_item";
        let mut statement = self.conn.prepare(
            "SELECT item_id, state, app_source, app_scope, app_id, category, original_path, \
             bytes, entries, quarantined_at_ms, plan_id FROM recovery_item \
             ORDER BY quarantined_at_ms, item_id",
        )?;
        let mut rows = statement.query([])?;
        let mut items = Vec::new();
        while let Some(row) = rows.next()? {
            let item: String = row.get(0)?;
            let app_id: String = row.get(4)?;
            let original: String = row.get(6)?;
            let plan: String = row.get(10)?;
            items.push(RecoveryItemRow {
                item: parse_id(&item, T, "item_id")?,
                state: row.get(1)?,
                app: AppKey {
                    source: from_text(row.get(2)?, T, "app_source")?,
                    scope: from_text(row.get(3)?, T, "app_scope")?,
                    id: AppId::new(app_id).map_err(|_| bad(T, "app_id"))?,
                },
                category: from_text(row.get(5)?, T, "category")?,
                original: RelPath::parse(&original).map_err(|_| bad(T, "original_path"))?,
                bytes: from_db(row.get(7)?, T, "bytes")?,
                entries: from_db(row.get(8)?, T, "entries")?,
                quarantined_at_ms: from_db(row.get(9)?, T, "quarantined_at_ms")?,
                plan: parse_id(&plan, T, "plan_id")?,
            });
        }
        Ok(items)
    }

    // ---- removed applications ----

    /// Notes that a job verified the removal of an application. Once per application and job.
    pub fn record_removed_app(&mut self, row: &RemovedAppRow) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO removed_app (source, scope, app_id, name, version, verified_at_ms, job_id) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                to_text(&row.app.source, "source")?,
                to_text(&row.app.scope, "scope")?,
                row.app.id.as_str(),
                row.name,
                row.version,
                to_db(row.verified_at_ms, "verified_at_ms")?,
                row.job.to_string(),
            ],
        )?;
        Ok(())
    }

    /// Every removed application, oldest first.
    pub fn removed_apps(&self) -> Result<Vec<RemovedAppRow>, StoreError> {
        const T: &str = "removed_app";
        let mut statement = self.conn.prepare(
            "SELECT source, scope, app_id, name, version, verified_at_ms, job_id FROM removed_app \
             ORDER BY verified_at_ms, source, scope, app_id, job_id",
        )?;
        let mut rows = statement.query([])?;
        let mut apps = Vec::new();
        while let Some(row) = rows.next()? {
            let app_id: String = row.get(2)?;
            let job: String = row.get(6)?;
            apps.push(RemovedAppRow {
                app: AppKey {
                    source: from_text(row.get(0)?, T, "source")?,
                    scope: from_text(row.get(1)?, T, "scope")?,
                    id: AppId::new(app_id).map_err(|_| bad(T, "app_id"))?,
                },
                name: row.get(3)?,
                version: row.get(4)?,
                verified_at_ms: from_db(row.get(5)?, T, "verified_at_ms")?,
                job: parse_id(&job, T, "job_id")?,
            });
        }
        Ok(apps)
    }

    #[cfg(test)]
    pub(crate) fn connection(&self) -> &Connection {
        &self.conn
    }
}

const JOB_SELECT: &str =
    "SELECT id, kind, plan_id, state, stage, outcome, started_at_ms, finished_at_ms FROM job";

fn read_job(row: &rusqlite::Row<'_>) -> Result<JobRow, StoreError> {
    const T: &str = "job";
    let id: String = row.get(0)?;
    let kind: String = row.get(1)?;
    let plan: Option<String> = row.get(2)?;
    let state: String = row.get(3)?;
    let outcome: Option<String> = row.get(5)?;
    let finished: Option<i64> = row.get(7)?;
    Ok(JobRow {
        id: parse_id(&id, T, "id")?,
        kind: JobKind::parse(&kind).ok_or(bad(T, "kind"))?,
        plan: plan
            .map(|text| parse_id::<PlanId>(&text, T, "plan_id"))
            .transpose()?,
        state: JobState::parse(&state).ok_or(bad(T, "state"))?,
        stage: row.get(4)?,
        outcome: outcome
            .map(|text| JobOutcome::parse(&text).ok_or(bad(T, "outcome")))
            .transpose()?,
        started_at_ms: from_db(row.get(6)?, T, "started_at_ms")?,
        finished_at_ms: finished
            .map(|v| from_db(v, T, "finished_at_ms"))
            .transpose()?,
    })
}

fn plan_state(conn: &Connection, key: &str) -> Result<PlanState, StoreError> {
    let state: Option<String> = conn
        .query_row(
            "SELECT state FROM plan WHERE id = ?1",
            params![key],
            |row| row.get(0),
        )
        .optional()?;
    let state = state.ok_or(StoreError::UnknownPlan)?;
    PlanState::parse(&state).ok_or(bad("plan", "state"))
}

fn job_state(conn: &Connection, key: &str) -> Result<JobState, StoreError> {
    let state: Option<String> = conn
        .query_row("SELECT state FROM job WHERE id = ?1", params![key], |row| {
            row.get(0)
        })
        .optional()?;
    let state = state.ok_or(StoreError::UnknownJob)?;
    JobState::parse(&state).ok_or(bad("job", "state"))
}

fn bad(table: &'static str, column: &'static str) -> StoreError {
    StoreError::BadRow { table, column }
}

/// SQLite keeps whole numbers with a sign. A value above its range is refused, not cut.
fn to_db(value: u64, what: &'static str) -> Result<i64, StoreError> {
    i64::try_from(value).map_err(|_| StoreError::InvalidInput { what })
}

fn from_db(value: i64, table: &'static str, column: &'static str) -> Result<u64, StoreError> {
    u64::try_from(value).map_err(|_| bad(table, column))
}

fn parse_id<T: FromStr>(
    text: &str,
    table: &'static str,
    column: &'static str,
) -> Result<T, StoreError> {
    text.parse().map_err(|_| bad(table, column))
}

/// The JSON name of a core enum value, for example `app-bundle`. The database holds the same
/// texts as the journal and the manifests.
fn to_text<T: Serialize>(value: &T, what: &'static str) -> Result<String, StoreError> {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(text)) => Ok(text),
        _ => Err(StoreError::InvalidInput { what }),
    }
}

fn from_text<T: DeserializeOwned>(
    text: String,
    table: &'static str,
    column: &'static str,
) -> Result<T, StoreError> {
    serde_json::from_value(serde_json::Value::String(text)).map_err(|_| bad(table, column))
}

/// The same file, with the path of its folder free of links. The last name is kept as it is,
/// so a link in its place is still refused by SQLite.
#[cfg(unix)]
fn in_resolved_folder(path: &Path) -> Result<std::path::PathBuf, StoreError> {
    let cannot = |error: std::io::Error| StoreError::CannotOpen {
        message: error.kind().to_string(),
    };
    let name = path
        .file_name()
        .ok_or_else(|| cannot(std::io::ErrorKind::InvalidInput.into()))?;
    let folder = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    Ok(folder.canonicalize().map_err(cannot)?.join(name))
}

/// Elsewhere the path is used as it is given.
#[cfg(not(unix))]
fn in_resolved_folder(path: &Path) -> Result<std::path::PathBuf, StoreError> {
    Ok(path.to_path_buf())
}

/// Creates the file for the user only, if it is not there. SQLite gives its `-wal` and `-shm`
/// files the rights of the database file.
#[cfg(unix)]
fn create_private_file(path: &Path) -> Result<(), StoreError> {
    use std::os::unix::fs::OpenOptionsExt;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
    {
        Ok(_) => Ok(()),
        // Something is there already, also when it is a link: SQLite decides about it.
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(StoreError::CannotOpen {
            message: error.kind().to_string(),
        }),
    }
}

#[cfg(not(unix))]
fn create_private_file(_path: &Path) -> Result<(), StoreError> {
    Ok(())
}

#[cfg(unix)]
fn open_flags() -> OpenFlags {
    OpenFlags::empty()
}

/// Elsewhere SQLite creates the file. It lies in the user's own data folder.
#[cfg(not(unix))]
fn open_flags() -> OpenFlags {
    OpenFlags::SQLITE_OPEN_CREATE
}
