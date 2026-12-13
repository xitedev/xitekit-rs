-- Synthetic dataset for the password-change case (SQLite). The password lives where the application
-- keeps it; a runner provisions the values of actor.json through the backend's test adapter
-- (D76 item 1), so the hash here is a placeholder.
CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  email TEXT NOT NULL,
  password_hash TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
INSERT INTO users (id, name, email, password_hash, updated_at) VALUES (3, 'Member User', 'member@example.com', 'synthetic-placeholder-hash', '2026-12-01T09:00:00Z');
