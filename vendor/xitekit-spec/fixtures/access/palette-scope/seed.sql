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
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (7, 10, 'Bolt Seven', 'draft', NULL, '3.00', 'USD', 'BOLT-007', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (8, 20, 'Bolt Eight', 'draft', NULL, '3.00', 'USD', 'BOLT-008', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (9, 10, 'Bolt Nine', 'draft', NULL, '3.00', 'USD', 'BOLT-009', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (10, 20, 'Bolt Ten', 'draft', NULL, '3.00', 'USD', 'BOLT-010', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (11, 10, 'Bolt Eleven', 'draft', NULL, '3.00', 'USD', 'BOLT-011', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (12, 10, 'Bolt Twelve', 'draft', NULL, '3.00', 'USD', 'BOLT-012', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (13, 10, 'Bolt Thirteen', 'draft', NULL, '3.00', 'USD', 'BOLT-013', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (14, 20, 'Bolt Fourteen', 'draft', NULL, '3.00', 'USD', 'BOLT-014', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (15, 10, 'Pin 501 Fifteen', 'draft', NULL, '3.00', 'USD', 'PIN-015', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (16, 10, 'Pin 501 Sixteen', 'draft', NULL, '3.00', 'USD', 'PIN-016', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (17, 10, 'Pin 501 Seventeen', 'draft', NULL, '3.00', 'USD', 'PIN-017', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (18, 10, 'Nut Eighteen', 'draft', '+380501000018', '3.00', 'USD', 'NUT-018', NULL, '2026-12-01T09:00:00Z');
INSERT INTO items (id, team_id, name, status, phone, cost_amount, cost_currency, internal_code, discount_note, updated_at) VALUES (19, 20, 'Pin 501 Seventy', 'draft', NULL, '3.00', 'USD', 'PIN-019', NULL, '2026-12-01T09:00:00Z');
