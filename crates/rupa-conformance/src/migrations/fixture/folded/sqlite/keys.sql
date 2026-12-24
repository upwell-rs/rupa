-- Keys, checks and indexes.
CREATE TABLE teams (id INTEGER PRIMARY KEY, Code TEXT UNIQUE, name TEXT);
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    team INT REFERENCES TEAMS,
    lead INT CONSTRAINT lead_fk REFERENCES teams (ID) ON DELETE SET NULL ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED,
    code TEXT REFERENCES teams (code) MATCH SIMPLE ON DELETE RESTRICT NOT DEFERRABLE,
    later INT REFERENCES comes_later ON DELETE SET DEFAULT,
    boss INT,
    email TEXT NOT NULL UNIQUE ON CONFLICT REPLACE COLLATE NOCASE,
    age INT CHECK (age > 0),
    CONSTRAINT boss_fk FOREIGN KEY (BOSS) REFERENCES users ON DELETE NO ACTION
    CONSTRAINT mail_once UNIQUE (email, team),
    CHECK (length(email) > 3), CHECK (age < 200)
);
CREATE TABLE comes_later (a INT, b INT, PRIMARY KEY (a));
CREATE TABLE merged (
    a INT PRIMARY KEY, b TEXT, c TEXT COLLATE NOCASE,
    UNIQUE (a), UNIQUE (b), UNIQUE (b DESC), UNIQUE (b COLLATE nocase), UNIQUE (c), UNIQUE (c COLLATE NOCASE),
    UNIQUE (a, b), UNIQUE (b, a), UNIQUE ("A", [B])
);
CREATE TABLE rowids (i INTEGER UNIQUE, PRIMARY KEY (i));
CREATE TABLE unique_first (i INT, UNIQUE (i), PRIMARY KEY (i));

CREATE INDEX users_team ON users (team);
CREATE UNIQUE INDEX Users_Mail ON users (EMAIL COLLATE NOCASE DESC, "team" ASC);
CREATE INDEX users_lower ON users (lower(email), age + 1, (boss));
CREATE INDEX main.users_part ON users (age) WHERE age IS NOT NULL AND email <> 'a;b';
CREATE INDEX "odd (name" ON users ('code', [lead] , `later`);
CREATE INDEX IF NOT EXISTS users_team ON users (age);
CREATE INDEX IF NOT EXISTS users_id ON users (id);
CREATE INDEX merged_twice ON merged (b, b COLLATE NOCASE);

-- next
DROP INDEX USERS_TEAM;
DROP INDEX IF EXISTS main.users_id;
DROP INDEX IF EXISTS nothing_here;
CREATE INDEX users_team ON users (team, age DESC);
DROP TABLE merged;
CREATE INDEX merged_twice ON teams (name);
CREATE UNIQUE INDEX teams_part ON teams (Name) WHERE code IN ('a', 'b') -- the end
;

CREATE TABLE sales (state TEXT CHECK (state IN ("new", "paid")));
CREATE INDEX sales_state ON sales ("state") WHERE "state" <> 'new';
