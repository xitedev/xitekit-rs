-- Synthetic dataset for the detail widget reorder case (SQLite). Menu entries are items whose parent_id names their menu.
CREATE TABLE teams (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL
);
CREATE TABLE items (
  id INTEGER PRIMARY KEY,
  team_id INTEGER NOT NULL REFERENCES teams (id),
  parent_id INTEGER REFERENCES items (id),
  name TEXT NOT NULL,
  position INTEGER NOT NULL
);
INSERT INTO teams (id, name) VALUES (10, 'Team Ten'), (20, 'Team Twenty');
INSERT INTO items (id, team_id, parent_id, name, position) VALUES (1, 10, NULL, 'Alpha Menu', 1);
INSERT INTO items (id, team_id, parent_id, name, position) VALUES (2, 10, NULL, 'Beta Menu', 2);
INSERT INTO items (id, team_id, parent_id, name, position) VALUES (3, 20, NULL, 'Gamma Menu', 3);
INSERT INTO items (id, team_id, parent_id, name, position) VALUES (11, 10, 1, 'Home Link', 11);
INSERT INTO items (id, team_id, parent_id, name, position) VALUES (12, 10, 1, 'Shop Link', 12);
INSERT INTO items (id, team_id, parent_id, name, position) VALUES (13, 20, 1, 'Partner Link', 13);
INSERT INTO items (id, team_id, parent_id, name, position) VALUES (14, 10, 1, 'Help Link', 14);
INSERT INTO items (id, team_id, parent_id, name, position) VALUES (21, 10, 2, 'Blog Link', 21);
INSERT INTO items (id, team_id, parent_id, name, position) VALUES (22, 10, 2, 'News Link', 22);
INSERT INTO items (id, team_id, parent_id, name, position) VALUES (31, 20, 3, 'Docs Link', 31);
INSERT INTO items (id, team_id, parent_id, name, position) VALUES (32, 20, 3, 'Status Link', 32);
INSERT INTO items (id, team_id, parent_id, name, position) VALUES (33, 10, 3, 'Forum Link', 33);
INSERT INTO items (id, team_id, parent_id, name, position) VALUES (34, 10, 3, 'Events Link', 34);
