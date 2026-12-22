-- What a schema doesn't hold leaves it as it is.

CREATE TABLE logs (id serial PRIMARY KEY, line text, at timestamptz DEFAULT now());
CREATE SEQUENCE counts START 5;
CREATE OR REPLACE FUNCTION touch() RETURNS trigger LANGUAGE plpgsql AS $body$
BEGIN
    -- DROP TABLE logs;
    NEW.at := now(); CREATE TEMP TABLE logs2 (id int);
    RETURN NEW;
END
$body$;
CREATE PROCEDURE clean() LANGUAGE sql SET search_path = public AS 'DELETE FROM logs; DROP TABLE logs';
CREATE TRIGGER touched BEFORE UPDATE ON logs FOR EACH ROW EXECUTE FUNCTION touch();
CREATE MATERIALIZED VIEW lines AS SELECT line FROM logs;
CREATE UNIQUE INDEX ON lines (line);
CREATE INDEX lines_line ON lines (line);
-- next
INSERT INTO logs (line) VALUES ('CREATE TABLE x (id int);'), ('b') ON CONFLICT DO NOTHING;
UPDATE logs SET line = upper(line) WHERE id IN (SELECT max(id) FROM logs);
DELETE FROM logs WHERE id < 0;
WITH gone AS (DELETE FROM logs WHERE id = 100 RETURNING *) INSERT INTO logs (line) SELECT line FROM gone;
SELECT setval('logs_id_seq', (SELECT max(id) FROM logs));
SELECT count(*) FROM logs WHERE line LIKE '%a%';
TRUNCATE logs RESTART IDENTITY;
CREATE TEMPORARY TABLE logs (other int) ON COMMIT DROP;
ALTER TABLE logs ADD COLUMN more int;
CREATE INDEX ON logs (more);
DROP TABLE logs;
CREATE TEMP TABLE kept AS SELECT 1 AS one;
DROP TABLE kept;
ALTER TABLE logs ADD COLUMN level int;
-- next
ALTER SEQUENCE counts INCREMENT BY 2;
ALTER SEQUENCE counts RENAME TO amounts;
ALTER SEQUENCE logs_id_seq OWNED BY logs.id;
ALTER TRIGGER touched ON logs RENAME TO reached;
ALTER FUNCTION touch() RENAME TO reach;
ALTER INDEX lines_line RENAME TO lines_text;
-- next
REFRESH MATERIALIZED VIEW lines;
DROP INDEX lines_text;
DROP MATERIALIZED VIEW lines;
DROP TRIGGER reached ON logs;
DROP FUNCTION IF EXISTS reach(), missing(int);
DROP PROCEDURE clean();
DROP SEQUENCE amounts CASCADE;
ANALYZE logs;
SET LOCAL lock_timeout = '5s';
LOCK TABLE logs IN EXCLUSIVE MODE;
GRANT SELECT ON logs TO PUBLIC;
REVOKE ALL ON logs FROM PUBLIC;
CREATE POLICY seen ON logs FOR SELECT USING (id > 0);
CREATE RULE silent AS ON DELETE TO logs DO INSTEAD NOTHING;
