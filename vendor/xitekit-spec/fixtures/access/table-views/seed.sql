-- Synthetic dataset for the saved views case (SQLite, D246).
CREATE TABLE teams (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL
);
CREATE TABLE items (
  id INTEGER PRIMARY KEY,
  team_id INTEGER NOT NULL REFERENCES teams (id),
  name TEXT NOT NULL,
  status TEXT NOT NULL,
  phone TEXT,
  internal_code TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
INSERT INTO teams (id, name) VALUES (10, 'Team Ten'), (20, 'Team Twenty');
INSERT INTO items (id, team_id, name, status, phone, internal_code, updated_at) VALUES (1, 10, 'Alpha Widget', 'draft', '+380501234567', 'AC-001', '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, internal_code, updated_at) VALUES (2, 10, 'Beta Gadget', 'published', '+12025550143', 'AC-002', '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, internal_code, updated_at) VALUES (3, 20, 'Gamma Tool', 'draft', '+12025550188', 'AC-003', '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, internal_code, updated_at) VALUES (4, 20, 'Delta Part', 'published', NULL, 'AC-004', '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, internal_code, updated_at) VALUES (5, 10, 'Epsilon Kit', 'draft', NULL, 'AC-005', '2026-12-01T09:00:00Z');
