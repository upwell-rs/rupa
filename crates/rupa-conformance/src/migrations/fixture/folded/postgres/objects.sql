CREATE SCHEMA tenant;
CREATE SCHEMA IF NOT EXISTS tenant;
CREATE EXTENSION IF NOT EXISTS citext;
CREATE EXTENSION IF NOT EXISTS citext;
CREATE TYPE mood AS ENUM ('fine', 'low');
CREATE DOMAIN email AS text;
CREATE TABLE people (id serial PRIMARY KEY, name varchar(20), mood mood, changed timestamptz(3));
CREATE TABLE tenant.visits (visitor int, note text);
CREATE FUNCTION touch() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RETURN NEW; END $$;
CREATE FUNCTION pick(int) RETURNS int LANGUAGE sql AS 'SELECT $1';
CREATE FUNCTION pick(a text, b varchar(3)[] DEFAULT NULL) RETURNS int LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION pick(INOUT a mood, OUT b int, VARIADIC c numeric(3, 1)[]) LANGUAGE sql
    AS 'SELECT $1, 1';
CREATE FUNCTION tenant.pick(char(3), bit(2), bit varying(4), "char", interval minute, timestamp(3) with time zone,
    float(20), double precision, dec, time(2)) RETURNS int LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION named(people, people.name%TYPE, people.changed%TYPE, email, tenant.visits[]) RETURNS SETOF people
    LANGUAGE sql AS 'SELECT * FROM people';
CREATE PROCEDURE clean(a int, OUT b int) LANGUAGE sql AS 'SELECT 1';
CREATE PROCEDURE clean(a int, b text) LANGUAGE sql AS 'SELECT 1';
CREATE AGGREGATE total(int) (SFUNC = int4pl, STYPE = int, INITCOND = '0');
CREATE AGGREGATE total(*) (SFUNC = int8inc, STYPE = bigint, INITCOND = '0');
CREATE AGGREGATE middle(double precision ORDER BY anyelement) (SFUNC = ordered_set_transition,
    STYPE = internal, FINALFUNC = percentile_disc_final, FINALFUNC_EXTRA);
CREATE SEQUENCE numbers;
CREATE SEQUENCE IF NOT EXISTS numbers START 5;
CREATE SEQUENCE tenant.counts AS int;
CREATE VIEW names AS SELECT name FROM people;
CREATE VIEW tenant.moods (mood, n) AS SELECT mood, count(*) FROM public.people GROUP BY mood;
CREATE MATERIALIZED VIEW totals AS SELECT count(*) AS n FROM people WITH NO DATA;
CREATE MATERIALIZED VIEW IF NOT EXISTS totals AS SELECT 1 AS n;
CREATE TRIGGER touched BEFORE UPDATE OF name ON people FOR EACH ROW EXECUTE FUNCTION touch();
CREATE TRIGGER touched BEFORE UPDATE ON tenant.visits FOR EACH ROW EXECUTE FUNCTION touch();
CREATE CONSTRAINT TRIGGER checked AFTER INSERT ON people DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW WHEN (NEW.id > 0) EXECUTE FUNCTION touch();
-- next
CREATE OR REPLACE FUNCTION pick(int4) RETURNS int LANGUAGE sql AS 'SELECT 2';
CREATE OR REPLACE FUNCTION fresh() RETURNS int LANGUAGE sql AS 'SELECT 2';
CREATE OR REPLACE PROCEDURE clean(a int, OUT b int) LANGUAGE sql AS 'SELECT 1';
CREATE OR REPLACE AGGREGATE total(integer) (SFUNC = int4pl, STYPE = int);
CREATE OR REPLACE VIEW names AS SELECT name, 1 AS one FROM people;
CREATE OR REPLACE TRIGGER touched AFTER UPDATE ON people FOR EACH ROW EXECUTE FUNCTION touch();
ALTER FUNCTION pick(int) RENAME TO choose;
ALTER ROUTINE choose(int) SET SCHEMA tenant;
ALTER FUNCTION touch RENAME TO touching;
ALTER FUNCTION touching() SET search_path = public;
ALTER PROCEDURE clean(int, text) RENAME TO cleaned;
ALTER PROCEDURE cleaned SET SCHEMA tenant;
ALTER AGGREGATE total(*) RENAME TO everything;
ALTER AGGREGATE everything(*) SET SCHEMA tenant;
ALTER SEQUENCE numbers RENAME TO figures;
ALTER SEQUENCE figures SET SCHEMA tenant;
ALTER SEQUENCE tenant.counts OWNED BY tenant.visits.visitor;
ALTER VIEW names RENAME TO called;
ALTER VIEW called RENAME COLUMN one TO two;
ALTER VIEW called SET SCHEMA tenant;
ALTER MATERIALIZED VIEW totals RENAME TO sums;
ALTER MATERIALIZED VIEW IF EXISTS sums SET SCHEMA tenant;
ALTER TRIGGER touched ON people RENAME TO renamed;
ALTER TYPE mood RENAME TO feeling;
ALTER TABLE people RENAME TO persons;
ALTER DOMAIN email SET SCHEMA tenant;
ALTER EXTENSION citext SET SCHEMA tenant;
-- next
ALTER SEQUENCE tenant.counts OWNED BY NONE;
ALTER SEQUENCE people_id_seq OWNED BY NONE;
CREATE SEQUENCE owned OWNED BY persons.id;
CREATE OR REPLACE FUNCTION pick(INOUT a feeling, OUT b int, VARIADIC c numeric[]) LANGUAGE sql
    AS 'SELECT $1, 2';
DROP TRIGGER renamed ON persons;
CREATE TRIGGER renamed BEFORE UPDATE ON persons FOR EACH ROW EXECUTE PROCEDURE touching();
ALTER TABLE tenant.visits SET SCHEMA public;
ALTER TABLE persons SET SCHEMA tenant;
CREATE VIEW reading AS SELECT visitor FROM visits;
CREATE VIEW reader AS SELECT visitor FROM reading;
CREATE FUNCTION atomic(a int) RETURNS bigint LANGUAGE sql RETURN (SELECT count(*) FROM reader);
CREATE FUNCTION beside(a int) RETURNS bigint LANGUAGE sql AS 'SELECT count(*) FROM reader';
-- next
DROP VIEW reading CASCADE;
DROP FUNCTION fresh;
DROP FUNCTION IF EXISTS fresh, never(int), pick(nosuch);
DROP FUNCTION pick(text, varchar[]), tenant.choose(IN a int);
DROP PROCEDURE clean(int, OUT int);
DROP ROUTINE IF EXISTS tenant.cleaned(int, text), clean;
DROP AGGREGATE total(int), tenant.everything(*);
DROP AGGREGATE middle(float8 ORDER BY anyelement);
DROP SEQUENCE tenant.figures, tenant.counts;
DROP MATERIALIZED VIEW tenant.sums;
DROP TRIGGER IF EXISTS nothing ON visits;
DROP TRIGGER IF EXISTS nothing ON nowhere;
DROP TYPE feeling CASCADE;
CREATE FUNCTION fresh() RETURNS int LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION reading(int) RETURNS int LANGUAGE sql AS 'SELECT 1';
CREATE VIEW reading AS SELECT 1 AS one;
-- next
CREATE TABLE plain (a int, b int DEFAULT 1);
CREATE VIEW on_plain AS SELECT a FROM plain;
CREATE VIEW on_both AS SELECT p.a, p.b FROM plain p;
CREATE FUNCTION rows(plain) RETURNS int LANGUAGE sql AS 'SELECT 1';
CREATE TRIGGER of_b BEFORE UPDATE OF b ON plain FOR EACH ROW EXECUTE FUNCTION touching();
CREATE TRIGGER of_any BEFORE UPDATE ON plain FOR EACH ROW EXECUTE FUNCTION touching();
ALTER TABLE plain DROP COLUMN b CASCADE;
-- next
DROP TABLE plain CASCADE;
CREATE TABLE plain (a int);
CREATE TRIGGER of_any BEFORE UPDATE ON plain FOR EACH ROW EXECUTE FUNCTION touching();
DROP FUNCTION touching() CASCADE;
CREATE TEMP VIEW fleeting AS SELECT a FROM plain;
CREATE TEMP SEQUENCE brief;
CREATE TEMP TABLE reading AS SELECT 1 AS a;
DROP VIEW fleeting;
-- next
CREATE TABLE tenant.held (a int);
CREATE VIEW outside AS SELECT a FROM tenant.held;
CREATE FUNCTION tenant.inside() RETURNS int LANGUAGE sql AS 'SELECT 1';
DROP VIEW outside;
DROP TABLE tenant.persons, tenant.held CASCADE;
DROP EXTENSION citext;
DROP DOMAIN IF EXISTS tenant.email CASCADE;
ALTER SCHEMA tenant RENAME TO lodger;
ALTER SCHEMA lodger RENAME TO tenant;
DROP SCHEMA tenant CASCADE;
CREATE SCHEMA tenant;
CREATE FUNCTION tenant.inside() RETURNS int LANGUAGE sql AS 'SELECT 1';
DROP SCHEMA tenant CASCADE;
