-- Migration 1: the first schema. IDs and digests are hex text, times are milliseconds since 1970.
CREATE TABLE plan (id TEXT PRIMARY KEY, kind TEXT NOT NULL, digest TEXT NOT NULL, canonical BLOB NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('ready','executing','finished','expired','discarded')),
  outcome TEXT, created_at_ms INTEGER NOT NULL, expires_at_ms INTEGER NOT NULL, started_at_ms INTEGER,
  finished_at_ms INTEGER, job_id TEXT) STRICT;
CREATE TABLE job (id TEXT PRIMARY KEY, kind TEXT NOT NULL, plan_id TEXT REFERENCES plan(id),
  state TEXT NOT NULL CHECK (state IN ('running','cancel-requested','finished')), stage TEXT, outcome TEXT,
  started_at_ms INTEGER NOT NULL, finished_at_ms INTEGER) STRICT;
CREATE TABLE action_result (job_id TEXT NOT NULL REFERENCES job(id), idx INTEGER NOT NULL, action TEXT NOT NULL,
  result TEXT NOT NULL, reason TEXT, item_id TEXT, PRIMARY KEY (job_id, idx)) STRICT;
-- plan_id here and job_id in removed_app are not foreign keys: history may be pruned, items may not.
CREATE TABLE recovery_item (item_id TEXT PRIMARY KEY, state TEXT NOT NULL, app_source TEXT NOT NULL,
  app_scope TEXT NOT NULL, app_id TEXT NOT NULL, category TEXT NOT NULL, original_path TEXT NOT NULL,
  bytes INTEGER NOT NULL, entries INTEGER NOT NULL, quarantined_at_ms INTEGER NOT NULL, plan_id TEXT NOT NULL) STRICT;
CREATE TABLE removed_app (source TEXT NOT NULL, scope TEXT NOT NULL, app_id TEXT NOT NULL, name TEXT NOT NULL,
  version TEXT, verified_at_ms INTEGER NOT NULL, job_id TEXT NOT NULL, PRIMARY KEY (source, scope, app_id, job_id)) STRICT;
CREATE INDEX job_started ON job (started_at_ms);
