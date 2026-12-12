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
  share TEXT,
  opens_at TEXT,
  active INTEGER,
  contact_email TEXT,
  ref TEXT,
  serial INTEGER,
  kind TEXT,
  tier INTEGER,
  updated_at TEXT NOT NULL
);
INSERT INTO teams (id, name) VALUES (10, 'Team Ten'), (20, 'Team Twenty'), (30, 'Team Thirty');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, due_on, weight, share, opens_at, active, contact_email, ref, serial, kind, tier, updated_at) VALUES (1, 10, 'Alpha Widget', 'draft', '+380501234567', '12.50', 'USD', 'AC-001', NULL, '2026-12-15', '0.75', '12.5', '09:30', 1, 'ops@example.com', '3f2c9a40-5b1e-4c7d-9e2a-0b8f6d1c4a57', 100245, 'tool', 2, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, due_on, weight, share, opens_at, active, contact_email, ref, serial, kind, tier, updated_at) VALUES (2, 10, 'Beta Gadget', 'published', '+12025550143', '99.00', 'USD', 'AC-002', NULL, '2027-01-31', '4', '7', '10:00', 1, 'beta@example.com', '0c1d2e3f-4a5b-4c6d-8e7f-a0b1c2d3e4f5', 2, 'part', 1, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, due_on, weight, share, opens_at, active, contact_email, ref, serial, kind, tier, updated_at) VALUES (3, 20, 'Gamma Tool', 'draft', '+12025550188', '5.25', 'USD', 'AC-003', NULL, '2026-12-20', '3.5', '0.25', '07:05', 1, 'gamma@example.com', '9a8b7c6d-5e4f-4a3b-8c2d-1e0f9a8b7c6d', 3000, 'kit', 3, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, due_on, weight, share, opens_at, active, contact_email, ref, serial, kind, tier, updated_at) VALUES (4, 20, 'Delta Part', 'archived', '+12025550199', '0.99', 'USD', 'AC-004', NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, due_on, weight, share, opens_at, active, contact_email, ref, serial, kind, tier, updated_at) VALUES (5, 10, 'Epsilon Kit', 'archived', NULL, '1200', 'JPY', 'AC-005', NULL, NULL, '12', '40', '18:00:15', 0, NULL, NULL, 7, 'kit', NULL, '2026-11-20T08:30:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, due_on, weight, share, opens_at, active, contact_email, ref, serial, kind, tier, updated_at) VALUES (6, 30, 'Zeta Set', 'draft', '+12025550111', '40.00', 'EUR', 'AC-006', NULL, '2026-12-01', '0.1', '100', '23:59', 0, 'zeta@example.com', '11111111-2222-4333-8444-555555555555', 6, 'tool', 1, '2026-12-01T09:00:00Z');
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
