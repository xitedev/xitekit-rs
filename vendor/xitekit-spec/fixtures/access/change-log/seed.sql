CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT NOT NULL, team_id INTEGER NOT NULL);
INSERT INTO users (id, name, email, team_id) VALUES
  (1, 'Admin User', 'admin@example.com', 10),
  (2, 'Manager User', 'manager@example.com', 10),
  (3, 'Other Lead', 'other.lead@example.net', 20);

CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL, price TEXT, note TEXT, internal_code TEXT, team_id INTEGER NOT NULL);
INSERT INTO items (id, name, price, note, internal_code, team_id) VALUES
  (1, 'Alpha Widget', '12.50', 'Handle with care', 'AC-0002', 10),
  (2, 'Beta Gadget', '6.00', 'New stock', NULL, 10),
  (3, 'Gamma Tool Pro', '40.00', NULL, NULL, 20);

CREATE TABLE suppliers (id INTEGER PRIMARY KEY, name TEXT NOT NULL, team_id INTEGER NOT NULL);
INSERT INTO suppliers (id, name, team_id) VALUES (1, 'Acme Supply Co', 10);

CREATE TABLE activity_log (
  id INTEGER PRIMARY KEY,
  log_name TEXT NOT NULL,
  description TEXT NOT NULL,
  subject_type TEXT NOT NULL,
  subject_id INTEGER NOT NULL,
  event TEXT NOT NULL,
  causer_type TEXT,
  causer_id INTEGER,
  attribute_changes TEXT NOT NULL,
  properties TEXT NOT NULL,
  batch_uuid TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT
);
INSERT INTO activity_log (id, log_name, description, subject_type, subject_id, event, causer_type, causer_id, attribute_changes, properties, batch_uuid, created_at, updated_at) VALUES
  (1, 'xk', 'created', 'item', 1, 'created', 'user', 2, '{"attributes":{"name":"Alpha Widget","price":"10.00","note":"Fragile","internal_code":"AC-0001","team_id":10}}', '{"xitekit":{"v":1,"origin":"ui","scope":{"team_id":10}}}', NULL, '2026-12-01T09:00:00Z', NULL),
  (2, 'xk', 'updated', 'item', 1, 'updated', 'user', 2, '{"old":{"price":"10.00"},"attributes":{"price":"12.50"}}', '{"xitekit":{"v":1,"origin":"ui","scope":{"team_id":10}}}', NULL, '2026-12-01T09:10:00Z', NULL),
  (3, 'xk', 'updated', 'item', 1, 'updated', 'user', 1, '{"old":{"internal_code":"AC-0001"},"attributes":{"internal_code":"AC-0002"}}', '{"xitekit":{"v":1,"origin":"api","scope":{"team_id":10}}}', NULL, '2026-12-01T09:20:00Z', NULL),
  (4, 'xk', 'updated', 'item', 1, 'updated', 'user', 3, '{"old":{"note":"Fragile"},"attributes":{"note":"Handle with care"}}', '{"xitekit":{"v":1,"origin":"mcp","secretChanged":["api_token"],"scope":{"team_id":10}}}', NULL, '2026-12-01T09:30:00Z', NULL),
  (5, 'xk', 'updated', 'item', 3, 'updated', 'user', 3, '{"old":{"name":"Gamma Tool"},"attributes":{"name":"Gamma Tool Pro"}}', '{"xitekit":{"v":1,"origin":"ui","scope":{"team_id":20}}}', NULL, '2026-12-01T09:40:00Z', NULL),
  (6, 'xk', 'deleted', 'item', 4, 'deleted', 'user', 2, '{"old":{"name":"Delta Part","team_id":10}}', '{"xitekit":{"v":1,"origin":"console","scope":{"team_id":10}}}', NULL, '2026-12-01T09:50:00Z', NULL),
  (7, 'xk', 'deleted', 'item', 5, 'deleted', NULL, NULL, '{"old":{"name":"Epsilon Kit","team_id":10}}', '{"xitekit":{"v":1,"origin":"system"}}', NULL, '2026-12-01T10:00:00Z', NULL),
  (8, 'xk', 'deleted', 'item', 6, 'deleted', 'user', 3, '{"old":{"name":"Zeta Box","team_id":20}}', '{"xitekit":{"v":1,"origin":"ui","scope":{"team_id":20}}}', NULL, '2026-12-01T10:10:00Z', NULL),
  (9, 'xk', 'updated', 'vault', 1, 'updated', 'user', 1, '{"old":{"code":"V-123-sealed"},"attributes":{"code":"V-456-sealed"}}', '{"xitekit":{"v":1,"origin":"ui"}}', NULL, '2026-12-01T10:20:00Z', NULL),
  (10, 'xk', 'updated', 'supplier', 1, 'updated', 'user', 2, '{"old":{"name":"Acme Supply"},"attributes":{"name":"Acme Supply Co"}}', '{"xitekit":{"v":1,"origin":"queue","scope":{"team_id":10}}}', NULL, '2026-12-01T10:30:00Z', NULL),
  (11, 'xk', 'created', 'item', 2, 'created', 'user', 2, '{"attributes":{"name":"Beta Gadget","price":"5.00","api_token":"tok-legacy-0000-secret","team_id":10}}', '{"xitekit":{"v":1,"origin":"ui","scope":{"team_id":10}}}', NULL, '2026-12-01T10:40:00Z', NULL),
  (12, 'xk', 'updated', 'item', 2, 'updated', 'user', 2, '{"old":{"price":"5.00","note":null},"attributes":{"price":"6.00","note":"New stock"}}', '{"xitekit":{"v":1,"origin":"ui","scope":{"team_id":10}}}', NULL, '2026-12-01T10:50:00Z', NULL);
