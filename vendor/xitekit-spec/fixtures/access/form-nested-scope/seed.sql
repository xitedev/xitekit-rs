-- Synthetic dataset for the nested-form access case (SQLite).
CREATE TABLE orders (
  id INTEGER PRIMARY KEY,
  team_id INTEGER NOT NULL,
  name TEXT NOT NULL,
  address_city TEXT,
  address_code TEXT,
  address_note TEXT,
  lines TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
INSERT INTO orders (id, team_id, name, address_city, address_code, address_note, lines, updated_at) VALUES (1, 10, 'Order One', 'Kyiv', 'GATE-7731', 'Leave at the door', '[{"price":"19.99","qty":"2","sku":"A-1"},{"price":"5.55","qty":"1","sku":"B-2"}]', '2026-12-01T09:00:00Z');
INSERT INTO orders (id, team_id, name, address_city, address_code, address_note, lines, updated_at) VALUES (2, 20, 'Order Two', 'Odesa', 'GATE-4410', 'Ring twice', '[{"price":"7.77","qty":"3","sku":"C-3"}]', '2026-12-01T09:00:00Z');
INSERT INTO orders (id, team_id, name, address_city, address_code, address_note, lines, updated_at) VALUES (3, 10, 'Order Three', 'Dnipro', 'GATE-5562', 'Call first', '[{"price":"8.88","qty":"4","sku":"D-4"}]', '2026-12-01T09:00:00Z');
