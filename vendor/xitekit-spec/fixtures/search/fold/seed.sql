-- Synthetic catalogue for the accent folding cases (SQLite): the search seed plus accented and Cyrillic names (D247).
CREATE TABLE brands (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL
);
CREATE TABLE products (
  id INTEGER PRIMARY KEY,
  team_id INTEGER NOT NULL,
  name TEXT NOT NULL,
  sku TEXT NOT NULL,
  phone TEXT,
  status TEXT NOT NULL,
  brand_id INTEGER NOT NULL REFERENCES brands (id),
  note TEXT
);
CREATE TABLE variants (
  id INTEGER PRIMARY KEY,
  product_id INTEGER NOT NULL REFERENCES products (id),
  code TEXT NOT NULL
);
INSERT INTO brands (id, name) VALUES (1, 'Acme');
INSERT INTO brands (id, name) VALUES (2, 'Globex');
INSERT INTO brands (id, name) VALUES (3, 'Vector');
INSERT INTO brands (id, name) VALUES (4, 'Зоря');
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (1, 10, 'Acme Anvil', 'AN-100', '+1 (202) 555-0143', 'draft', 1);
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (2, 10, 'Acme Rocket Skates', 'RS-200', '+1 202 555 0188', 'published', 1);
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (3, 20, 'Globex Widget', 'gw-300', '+38 (050) 123-45-67', 'published', 2);
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (4, 10, 'Vector Widget Pro', 'VW-400', NULL, 'published', 3);
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (5, 10, 'Чайник Зоря', 'ZR-500', '+380 67 765 43 21', 'draft', 4);
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (6, 20, 'Widget 100%', 'WP-100', NULL, 'draft', 3);
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (7, 30, 'Spare_part', 'SP-007', '202.555.0111', 'archived', 2);
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (8, 10, 'Globex Rocket', 'GR-800', NULL, 'draft', 2);
INSERT INTO variants (id, product_id, code) VALUES (1, 1, 'anvil-xl');
INSERT INTO variants (id, product_id, code) VALUES (2, 3, 'blue');
INSERT INTO variants (id, product_id, code) VALUES (3, 3, 'red');
INSERT INTO variants (id, product_id, code) VALUES (4, 4, 'blue');
INSERT INTO variants (id, product_id, code) VALUES (5, 8, 'silver');
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (9, 10, 'Café Noisette', 'CN-909', NULL, 'draft', 1);
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (10, 10, 'Гайка M6', 'GK-916', NULL, 'draft', 1);
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (11, 10, 'Гаика M8', 'GK-918', NULL, 'draft', 1);
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (12, 10, 'Їжак Łódź', 'IZ-912', NULL, 'draft', 1);
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (13, 10, 'Ёлка', 'YO-913', NULL, 'draft', 1);
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (14, 10, 'Ўзбек', 'UZ-914', NULL, 'draft', 1);
INSERT INTO products (id, team_id, name, sku, phone, status, brand_id) VALUES (15, 10, 'Résumé Kit', 'RS-915', NULL, 'draft', 1);
