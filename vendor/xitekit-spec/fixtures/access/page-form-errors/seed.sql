-- Synthetic dataset for the page-form errors case (SQLite). The hash is a placeholder:
-- both submits fail the `required` rule before any password check runs.
CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  team_id INTEGER NOT NULL,
  name TEXT NOT NULL,
  email TEXT NOT NULL,
  password_hash TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
INSERT INTO users (id, team_id, name, email, password_hash, updated_at) VALUES (3, 10, 'Member User', 'member@example.com', 'synthetic-placeholder-hash', '2026-12-01T09:00:00Z');
