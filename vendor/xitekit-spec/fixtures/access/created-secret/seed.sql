-- Synthetic API keys (SQLite). Only a hash of a key is stored; the case never reads it.
CREATE TABLE api_keys (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  secret_hash TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
INSERT INTO api_keys (id, name, secret_hash, updated_at) VALUES (1, 'Build key', 'sha256:0000000000000000000000000000000000000000000000000000000000000001', '2026-12-01T09:00:00Z');
INSERT INTO api_keys (id, name, secret_hash, updated_at) VALUES (2, 'Export key', 'sha256:0000000000000000000000000000000000000000000000000000000000000002', '2026-12-01T09:00:00Z');
