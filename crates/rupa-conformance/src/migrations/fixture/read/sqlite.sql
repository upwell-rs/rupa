CREATE TABLE people (
    id INTEGER PRIMARY KEY,
    org INT NOT NULL,
    "Name" VARCHAR(40) NOT NULL,
    amount INTEGER NOT NULL DEFAULT 0,
    doubled INTEGER GENERATED ALWAYS AS (amount * 2) VIRTUAL,
    tripled INTEGER GENERATED ALWAYS AS (amount * 3) STORED,
    empty TEXT DEFAULT NULL,
    nested TEXT DEFAULT ((null)),
    word TEXT DEFAULT 'NULL',
    price MONEY,
    untyped,
    UNIQUE ("Name", org),
    UNIQUE (id, amount)
);
CREATE UNIQUE INDEX people_lower ON people (lower("Name") COLLATE NOCASE DESC, org, substr("Name", 1, 2)) WHERE amount > 0;
CREATE INDEX people_amount ON people (amount DESC, id);
CREATE TABLE teams (org INT, code TEXT, PRIMARY KEY (org, code)) WITHOUT ROWID;
CREATE TABLE tags (name TEXT PRIMARY KEY, desc TEXT);
CREATE INDEX tags_desc ON tags (name || desc, name || desc DESC, desc DESC);
CREATE TABLE visits (
    visitor INTEGER REFERENCES PEOPLE ON DELETE CASCADE ON UPDATE RESTRICT,
    team_org INT,
    team_code TEXT,
    lost INTEGER REFERENCES missing,
    FOREIGN KEY (team_org, team_code) REFERENCES teams (ORG, code) ON DELETE SET NULL ON UPDATE SET DEFAULT
);
CREATE VIEW people_names AS SELECT "Name" FROM people;
CREATE VIRTUAL TABLE search USING fts5(title, body);
CREATE TRIGGER touched AFTER INSERT ON people BEGIN UPDATE people SET org = 1; END;
CREATE TRIGGER renamed INSTEAD OF UPDATE ON people_names BEGIN SELECT 1; END;
CREATE TEMP TRIGGER passing AFTER INSERT ON people BEGIN SELECT 1; END;
