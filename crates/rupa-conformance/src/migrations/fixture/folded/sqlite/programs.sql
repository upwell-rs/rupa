-- Statements beside the tables: views, triggers and rows.
CREATE TABLE log (id INTEGER PRIMARY KEY, what TEXT, n INT DEFAULT 0);
CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT, "end" INT);

CREATE TRIGGER IF NOT EXISTS notes_added AFTER INSERT ON notes FOR EACH ROW WHEN new.body IS NOT NULL
BEGIN
    INSERT INTO log (what) VALUES ('added; ' || new.body);
    UPDATE log SET n = CASE WHEN n > 9 THEN CASE n WHEN 10 THEN 1 ELSE 2 END ELSE n + 1 END;
    SELECT CASE WHEN new."end" < 0 THEN RAISE(ABORT, 'no; END') END;
END;
CREATE VIEW noted (body) AS SELECT body FROM notes;
CREATE VIEW IF NOT EXISTS main.logged AS SELECT what FROM log;
CREATE TRIGGER noted_added INSTEAD OF INSERT ON noted BEGIN INSERT INTO notes (body) VALUES (new.body); END;

INSERT INTO notes (body, "end") VALUES ('one', 1), ('two;', 2);
WITH more AS (SELECT 'three' AS body) INSERT INTO notes (body) SELECT body FROM more;
UPDATE OR IGNORE notes SET body = 'CREATE TABLE no (a INT)' WHERE id = 1;
REPLACE INTO notes (id, body) VALUES (1, 'x');
INSERT OR REPLACE INTO notes (id, body) VALUES (1, 'y');
DELETE FROM notes WHERE id = 2;
SELECT count(*) FROM notes;
VALUES (1);

-- next
DROP TRIGGER notes_added;
DROP VIEW IF EXISTS logged;
DROP VIEW noted;
CREATE TABLE logged (a INT);
CREATE TABLE noted (body TEXT /* what; it says */, -- its "text"
    n INT);
CREATE INDEX noted_n ON noted (n /* first */, abs(n) -- then
);
DROP TRIGGER IF EXISTS nothing_here;
