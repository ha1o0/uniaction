CREATE TABLE IF NOT EXISTS build_profiles (
  id TEXT PRIMARY KEY,
  account_id TEXT REFERENCES accounts(id) ON DELETE CASCADE,
  project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,
  platform TEXT NOT NULL,
  enabled INTEGER NOT NULL DEFAULT 0,
  data_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_build_profiles_project ON build_profiles(project_id, platform);

CREATE TABLE IF NOT EXISTS build_runners (
  id TEXT PRIMARY KEY,
  label TEXT NOT NULL,
  platform TEXT NOT NULL,
  token_hash TEXT NOT NULL UNIQUE,
  disabled INTEGER NOT NULL DEFAULT 0,
  last_seen_at TEXT,
  data_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_build_runners_label ON build_runners(label);

CREATE TABLE IF NOT EXISTS pipeline_runs (
  id TEXT PRIMARY KEY,
  request_id TEXT NOT NULL UNIQUE,
  request_hash TEXT NOT NULL,
  mode TEXT NOT NULL,
  version TEXT NOT NULL,
  build_number TEXT NOT NULL,
  dependency_run_id TEXT,
  status TEXT NOT NULL,
  create_tags INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL,
  data_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_pipeline_runs_created ON pipeline_runs(created_at DESC);
CREATE INDEX IF NOT EXISTS idx_pipeline_runs_status ON pipeline_runs(status);

CREATE TABLE IF NOT EXISTS pipeline_jobs (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL REFERENCES pipeline_runs(id) ON DELETE CASCADE,
  profile_id TEXT REFERENCES build_profiles(id) ON DELETE SET NULL,
  kind TEXT NOT NULL,
  platform TEXT NOT NULL,
  source_sha TEXT NOT NULL,
  tag TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL,
  attempt INTEGER NOT NULL DEFAULT 1,
  runner_id TEXT REFERENCES build_runners(id) ON DELETE SET NULL,
  lease_hash TEXT,
  lease_until TEXT,
  external_id TEXT,
  data_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_pipeline_jobs_run ON pipeline_jobs(run_id, status);
CREATE INDEX IF NOT EXISTS idx_pipeline_jobs_status ON pipeline_jobs(status);

CREATE TABLE IF NOT EXISTS pipeline_logs (
  job_id TEXT NOT NULL REFERENCES pipeline_jobs(id) ON DELETE CASCADE,
  attempt INTEGER NOT NULL,
  seq INTEGER NOT NULL,
  stream TEXT NOT NULL,
  text TEXT NOT NULL,
  PRIMARY KEY(job_id, attempt, seq)
);

CREATE TABLE IF NOT EXISTS pipeline_events (
  id TEXT PRIMARY KEY,
  run_id TEXT NOT NULL REFERENCES pipeline_runs(id) ON DELETE CASCADE,
  job_id TEXT,
  created_at TEXT NOT NULL,
  data_json TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_pipeline_events_run ON pipeline_events(run_id, created_at DESC);

PRAGMA user_version = 3;
