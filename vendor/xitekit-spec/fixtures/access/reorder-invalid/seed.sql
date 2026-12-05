-- Synthetic dataset for the invalid reorder case (SQLite). position holds the manual order.
CREATE TABLE teams (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL
);
CREATE TABLE items (
  id INTEGER PRIMARY KEY,
  team_id INTEGER NOT NULL REFERENCES teams (id),
  name TEXT NOT NULL,
  position INTEGER NOT NULL
);
INSERT INTO teams (id, name) VALUES (10, 'Team Ten'), (20, 'Team Twenty'), (30, 'Team Thirty');
INSERT INTO items (id, team_id, name, position) VALUES (1, 10, 'Alpha Widget', 1);
INSERT INTO items (id, team_id, name, position) VALUES (2, 10, 'Beta Gadget', 3);
INSERT INTO items (id, team_id, name, position) VALUES (3, 20, 'Gamma Tool', 2);
INSERT INTO items (id, team_id, name, position) VALUES (4, 20, 'Delta Part', 4);
INSERT INTO items (id, team_id, name, position) VALUES (5, 10, 'Epsilon Kit', 5);
INSERT INTO items (id, team_id, name, position) VALUES (6, 30, 'Zeta Set', 6);
