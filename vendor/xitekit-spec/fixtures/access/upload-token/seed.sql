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
  updated_at TEXT NOT NULL
);
INSERT INTO teams (id, name) VALUES (10, 'Team Ten'), (20, 'Team Twenty'), (30, 'Team Thirty');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (1, 10, 'Alpha Widget', 'draft', '+380501234567', '12.50', 'USD', 'AC-001', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (2, 10, 'Beta Gadget', 'published', '+12025550143', '99.00', 'USD', 'AC-002', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (3, 20, 'Gamma Tool', 'draft', '+12025550188', '5.25', 'USD', 'AC-003', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (4, 20, 'Delta Part', 'archived', '+12025550199', '0.99', 'USD', 'AC-004', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (5, 10, 'Epsilon Kit', 'archived', NULL, '1200', 'JPY', 'AC-005', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (6, 30, 'Zeta Set', 'draft', '+12025550111', '40.00', 'EUR', 'AC-006', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (7, 10, 'Eta Pack', 'draft', NULL, '3.00', 'USD', 'AC-007', NULL, '2026-12-01T09:00:00Z');
CREATE TABLE media (
  id INTEGER PRIMARY KEY,
  model_id INTEGER NOT NULL REFERENCES items (id),
  field TEXT NOT NULL,
  name TEXT NOT NULL,
  mime TEXT NOT NULL
);
INSERT INTO media (id, model_id, field, name, mime) VALUES (11, 1, 'gallery', 'front.png', 'image/png'), (12, 2, 'gallery', 'side.png', 'image/png'), (13, 1, 'photo', 'photo.png', 'image/png');
