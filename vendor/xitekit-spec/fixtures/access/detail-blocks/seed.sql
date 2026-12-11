-- Synthetic dataset shared by the access cases (SQLite).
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
  due_on TEXT,
  weight TEXT,
  updated_at TEXT NOT NULL
);
INSERT INTO teams (id, name) VALUES (10, 'Team Ten'), (20, 'Team Twenty'), (30, 'Team Thirty');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, due_on, weight, updated_at) VALUES (1, 10, 'Alpha Widget', 'draft', '+380501234567', '12.50', 'USD', 'AC-001', NULL, '2026-12-15', '0.75', '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, due_on, weight, updated_at) VALUES (2, 10, 'Beta Gadget', 'published', '+12025550143', '99.00', 'USD', 'AC-002', NULL, '2027-01-31', '4', '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, due_on, weight, updated_at) VALUES (3, 20, 'Gamma Tool', 'draft', '+12025550188', '5.25', 'USD', 'AC-003', NULL, '2026-12-20', '3.5', '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, due_on, weight, updated_at) VALUES (4, 20, 'Delta Part', 'archived', '+12025550199', '0.99', 'USD', 'AC-004', NULL, NULL, NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, due_on, weight, updated_at) VALUES (5, 10, 'Epsilon Kit', 'archived', NULL, '1200', 'JPY', 'AC-005', NULL, NULL, '12', '2026-11-20T08:30:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, due_on, weight, updated_at) VALUES (6, 30, 'Zeta Set', 'draft', '+12025550111', '40.00', 'EUR', 'AC-006', NULL, '2026-12-01', '0.1', '2026-12-01T09:00:00Z');
CREATE TABLE item_media (
  id INTEGER PRIMARY KEY,
  item_id INTEGER NOT NULL REFERENCES items (id),
  name TEXT NOT NULL,
  mime TEXT NOT NULL,
  kind TEXT NOT NULL
);
INSERT INTO item_media (id, item_id, name, mime, kind) VALUES (1, 1, 'photo.png', 'image/png', 'png');
INSERT INTO item_media (id, item_id, name, mime, kind) VALUES (2, 3, 'gamma.png', 'image/png', 'png');
INSERT INTO item_media (id, item_id, name, mime, kind) VALUES (3, 1, 'logo.svg', 'image/svg+xml', 'svg-script');
INSERT INTO item_media (id, item_id, name, mime, kind) VALUES (4, 2, 'notes.html', 'text/html', 'html');
