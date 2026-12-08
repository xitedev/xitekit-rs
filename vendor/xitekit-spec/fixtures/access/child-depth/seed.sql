-- Synthetic dataset for the nested child form case (SQLite).
CREATE TABLE categories (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  parent_id INTEGER REFERENCES categories (id)
);
INSERT INTO categories (id, name, parent_id) VALUES (1, 'Root', NULL);
