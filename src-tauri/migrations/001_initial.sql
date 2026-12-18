PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS accounts (
  id TEXT PRIMARY KEY, provider TEXT NOT NULL, name TEXT NOT NULL,
  base_url TEXT NOT NULL, auth_type TEXT NOT NULL, secret_ref TEXT NOT NULL UNIQUE,
  status TEXT NOT NULL, last_checked_at TEXT, data_json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS projects (
  id TEXT PRIMARY KEY, account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  external_id TEXT NOT NULL, full_name TEXT NOT NULL, enabled INTEGER NOT NULL DEFAULT 0,
  data_json TEXT NOT NULL, UNIQUE(account_id, external_id)
);
CREATE TABLE IF NOT EXISTS build_runs (
  id TEXT PRIMARY KEY, account_id TEXT REFERENCES accounts(id) ON DELETE CASCADE,
  project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
  source_type TEXT NOT NULL, status TEXT NOT NULL, started_at TEXT NOT NULL,
  data_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_runs_started ON build_runs(started_at DESC);
CREATE INDEX IF NOT EXISTS idx_runs_project ON build_runs(project_id, status);
CREATE TABLE IF NOT EXISTS artifacts (
  id TEXT PRIMARY KEY, run_id TEXT REFERENCES build_runs(id) ON DELETE SET NULL,
  project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
  account_id TEXT REFERENCES accounts(id) ON DELETE CASCADE,
  name TEXT NOT NULL, created_at TEXT NOT NULL, size_bytes INTEGER NOT NULL CHECK(size_bytes >= 0),
  data_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_artifacts_project ON artifacts(project_id, name, created_at DESC);
CREATE TABLE IF NOT EXISTS local_tasks (id TEXT PRIMARY KEY, data_json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS deploy_targets (id TEXT PRIMARY KEY, data_json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS notification_rules (id TEXT PRIMARY KEY, data_json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS preferences (id TEXT PRIMARY KEY CHECK(id = 'default'), data_json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS log_lines (
  run_id TEXT NOT NULL REFERENCES build_runs(id) ON DELETE CASCADE, seq INTEGER NOT NULL,
  stream TEXT NOT NULL, text TEXT NOT NULL, PRIMARY KEY(run_id, seq)
);
CREATE TABLE IF NOT EXISTS events (
  id TEXT PRIMARY KEY, created_at TEXT NOT NULL, data_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_events_created ON events(created_at DESC);
CREATE TABLE IF NOT EXISTS approvals (
  id TEXT PRIMARY KEY, operation TEXT NOT NULL, status TEXT NOT NULL,
  created_at TEXT NOT NULL, args_json TEXT NOT NULL, data_json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS deployments (
  id TEXT PRIMARY KEY, artifact_id TEXT NOT NULL, target_id TEXT NOT NULL,
  status TEXT NOT NULL, created_at TEXT NOT NULL, data_json TEXT NOT NULL
);
PRAGMA user_version = 1;
