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
CREATE TABLE item_events (
  id INTEGER PRIMARY KEY,
  item_id INTEGER NOT NULL REFERENCES items (id),
  at TEXT NOT NULL,
  field TEXT,
  text TEXT NOT NULL
);
INSERT INTO item_events (id, item_id, at, field, text) VALUES (1, 1, '2026-11-01T09:00:00Z', NULL, 'Created');
INSERT INTO item_events (id, item_id, at, field, text) VALUES (2, 1, '2026-11-02T09:00:00Z', 'internal_code', 'Internal code changed from AC-000 to AC-001');
INSERT INTO item_events (id, item_id, at, field, text) VALUES (3, 1, '2026-11-03T09:00:00Z', 'status', 'Status changed to draft');
INSERT INTO item_events (id, item_id, at, field, text) VALUES (4, 1, '2026-11-04T09:00:00Z', 'name', 'Renamed to Alpha Widget');
INSERT INTO item_events (id, item_id, at, field, text) VALUES (5, 1, '2026-11-05T09:00:00Z', 'status', 'Status changed to published');
INSERT INTO item_events (id, item_id, at, field, text) VALUES (6, 1, '2026-11-06T09:00:00Z', 'phone', 'Phone changed from +380501234500 to +380501234567');
INSERT INTO item_events (id, item_id, at, field, text) VALUES (7, 2, '2026-10-01T09:00:00Z', NULL, 'Created');
INSERT INTO item_events (id, item_id, at, field, text) VALUES (8, 2, '2026-10-02T09:00:00Z', 'status', 'Status changed to draft');
INSERT INTO item_events (id, item_id, at, field, text) VALUES (9, 2, '2026-10-03T09:00:00Z', 'name', 'Renamed to Beta Gadget');
INSERT INTO item_events (id, item_id, at, field, text) VALUES (10, 2, '2026-10-04T09:00:00Z', 'status', 'Status changed to published');
INSERT INTO item_events (id, item_id, at, field, text) VALUES (11, 3, '2026-11-09T09:00:00Z', NULL, 'Created');
CREATE TABLE item_notes (
  id INTEGER PRIMARY KEY,
  item_id INTEGER NOT NULL REFERENCES items (id),
  at TEXT NOT NULL,
  field TEXT,
  text TEXT NOT NULL
);
INSERT INTO item_notes (id, item_id, at, field, text) VALUES (1, 1, '2026-11-10T09:00:00Z', NULL, 'Supplier asked for a quote');
INSERT INTO item_notes (id, item_id, at, field, text) VALUES (2, 1, '2026-11-11T09:00:00Z', NULL, 'Quote sent to the supplier');
INSERT INTO item_notes (id, item_id, at, field, text) VALUES (3, 1, '2026-11-12T09:00:00Z', NULL, 'Supplier accepted the quote');
INSERT INTO item_notes (id, item_id, at, field, text) VALUES (4, 2, '2026-11-10T09:00:00Z', NULL, 'Waiting for photos');
