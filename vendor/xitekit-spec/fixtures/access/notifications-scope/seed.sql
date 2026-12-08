-- Seed of access/form-readonly with item 5 moved to team 20, plus a notifications table (D104).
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
  cost_amount TEXT NOT NULL,
  cost_currency TEXT NOT NULL,
  internal_code TEXT NOT NULL,
  discount_note TEXT,
  updated_at TEXT NOT NULL
);
INSERT INTO teams (id, name) VALUES (10, 'Team Ten'), (20, 'Team Twenty'), (30, 'Team Thirty');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (1, 10, 'Alpha Widget', 'draft', '+380501234567', '12.50', 'USD', 'AC-001', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (2, 10, 'Beta Gadget', 'published', '+12025550143', '99.00', 'USD', 'AC-002', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (3, 20, 'Gamma Tool', 'draft', '+12025550188', '5.25', 'USD', 'AC-003', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (4, 20, 'Delta Part', 'archived', '+12025550199', '0.99', 'USD', 'AC-004', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (5, 20, 'Epsilon Kit', 'archived', NULL, '1200', 'JPY', 'AC-005', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (6, 30, 'Zeta Set', 'draft', '+12025550111', '40.00', 'EUR', 'AC-006', NULL, '2026-12-01T09:00:00Z');

CREATE TABLE notifications (
  id TEXT PRIMARY KEY,
  user_id INTEGER NOT NULL,
  title TEXT NOT NULL,
  message TEXT,
  url TEXT,
  read_at TEXT,
  created_at TEXT NOT NULL
);
INSERT INTO notifications (id, user_id, title, message, url, read_at, created_at) VALUES ('n1', 1, 'Export ready', 'Your items export is ready.', '/exports/7', NULL, '2026-12-04T10:00:00Z');
INSERT INTO notifications (id, user_id, title, message, url, read_at, created_at) VALUES ('n2', 1, 'Audit finished', NULL, NULL, '2026-12-03T09:00:00Z', '2026-12-03T08:00:00Z');
INSERT INTO notifications (id, user_id, title, message, url, read_at, created_at) VALUES ('n3', 2, 'Item assigned', 'Alpha Widget was assigned to you.', '/items/1', NULL, '2026-12-04T11:00:00Z');
INSERT INTO notifications (id, user_id, title, message, url, read_at, created_at) VALUES ('n4', 2, 'Weekly digest', NULL, NULL, NULL, '2026-12-04T11:00:00Z');
INSERT INTO notifications (id, user_id, title, message, url, read_at, created_at) VALUES ('n5', 3, 'Payroll approved', 'Salary run 2026-11 approved.', '/payroll/11', NULL, '2026-12-04T09:00:00Z');
INSERT INTO notifications (id, user_id, title, message, url, read_at, created_at) VALUES ('n6', 1, 'Import failed', NULL, '/imports/3', NULL, '2026-12-04T07:00:00Z');
INSERT INTO notifications (id, user_id, title, message, url, read_at, created_at) VALUES ('n7', 2, 'Stock low', NULL, '/items/2', NULL, '2026-12-02T08:00:00Z');
INSERT INTO notifications (id, user_id, title, message, url, read_at, created_at) VALUES ('n8', 1, 'Backup done', NULL, '/backups/2', NULL, '2026-12-04T07:00:00Z');
INSERT INTO notifications (id, user_id, title, message, url, read_at, created_at) VALUES ('n10', 2, 'Price updated', NULL, '/items/3', '2026-12-02T09:00:00Z', '2026-12-01T08:00:00Z');
