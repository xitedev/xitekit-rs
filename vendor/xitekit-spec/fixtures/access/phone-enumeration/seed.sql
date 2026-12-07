-- Synthetic dataset for the phone-enumeration case (SQLite). The password lives where the application keeps it;
-- a runner provisions the values of actor.json through the backend's test adapter (D76 item 1), so the hash here
-- is a placeholder. A pending phone sign-up is session state only (D109), so no table holds it.
CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  phone TEXT NOT NULL,
  password_hash TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
INSERT INTO users (id, name, phone, password_hash, updated_at) VALUES (3, 'Member User', '+380501234567', 'synthetic-placeholder-hash', '2026-12-01T09:00:00Z');
