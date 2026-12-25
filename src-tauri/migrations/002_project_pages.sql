CREATE TABLE IF NOT EXISTS project_pages (
  id TEXT PRIMARY KEY,
  account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
  query TEXT NOT NULL,
  page INTEGER NOT NULL CHECK(page >= 1),
  data_json TEXT NOT NULL,
  UNIQUE(account_id, query, page)
);
PRAGMA user_version = 2;
