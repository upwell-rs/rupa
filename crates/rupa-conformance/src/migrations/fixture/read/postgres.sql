CREATE SCHEMA rupa_other;
CREATE TYPE mood AS ENUM ('sad', 'it''s, ok', 'happy');
ALTER TYPE mood ADD VALUE 'calm' BEFORE 'happy';
COMMENT ON TYPE mood IS 'How it feels';
CREATE TYPE rupa_other.level AS ENUM ('low', 'high');
CREATE TYPE empty_enum AS ENUM ();
CREATE DOMAIN positive AS integer NOT NULL DEFAULT 1 CHECK (VALUE > 0);
CREATE DOMAIN rupa_other.small_positive AS positive DEFAULT 2;
CREATE DOMAIN positive_or_nothing AS positive DEFAULT NULL;
CREATE DOMAIN late_base AS integer;
CREATE DOMAIN late AS late_base;
ALTER DOMAIN late_base SET DEFAULT 1;
CREATE TYPE rupa_other.address AS (
    street text, zip varchar(10), moods mood[], level rupa_other.level,
    floor positive, door rupa_other.small_positive
);
CREATE TYPE span AS RANGE (subtype = integer);
CREATE TABLE people (
    org integer,
    id bigint GENERATED ALWAYS AS IDENTITY,
    "Name" varchar(40) NOT NULL,
    dropped text,
    amount numeric(10, 2) DEFAULT 0 NOT NULL,
    doubled numeric(12, 2) GENERATED ALWAYS AS (amount * 2) STORED,
    feeling mood DEFAULT 'sad',
    feelings mood[],
    home rupa_other.address,
    level rupa_other.level,
    age positive,
    weight rupa_other.small_positive DEFAULT NULL,
    ticket serial,
    empty text DEFAULT NULL,
    grid integer[][],
    spread span,
    big numeric(30, 2),
    PRIMARY KEY (org, id),
    CONSTRAINT people_name UNIQUE ("Name", org)
);
ALTER TABLE people DROP COLUMN dropped;
COMMENT ON TABLE people IS 'Everyone';
COMMENT ON COLUMN people."Name" IS 'What they''re called';
CREATE UNIQUE INDEX people_lower ON people (lower("Name"), org DESC) INCLUDE (age) WHERE amount > 0;
CREATE INDEX people_amount ON people (amount);
CREATE TABLE parts (id integer PRIMARY KEY) PARTITION BY RANGE (id);
CREATE TABLE parts_low PARTITION OF parts FOR VALUES FROM (0) TO (10);
CREATE TABLE rupa_other.visits (
    visitor bigint,
    visitor_org integer,
    part integer DEFAULT 1,
    CONSTRAINT visits_person FOREIGN KEY (visitor_org, visitor)
        REFERENCES people (org, id) ON DELETE CASCADE ON UPDATE RESTRICT,
    CONSTRAINT visits_part FOREIGN KEY (part) REFERENCES parts ON DELETE SET DEFAULT ON UPDATE SET NULL
);
CREATE EXTENSION IF NOT EXISTS pg_trgm;
CREATE TABLE owned_by_extension (id integer);
CREATE TYPE owned_type AS ENUM ('x');
ALTER EXTENSION pg_trgm ADD TABLE owned_by_extension;
ALTER EXTENSION pg_trgm ADD TYPE owned_type;
CREATE DOMAIN owned_domain AS integer NOT NULL DEFAULT 1;
ALTER EXTENSION pg_trgm ADD DOMAIN owned_domain;
CREATE DOMAIN on_owned AS owned_domain;
CREATE TABLE domains (
    owned owned_domain,
    owned_empty owned_domain DEFAULT NULL,
    through on_owned,
    nothing positive_or_nothing,
    base late_base,
    late late
);
CREATE VIEW people_names AS SELECT "Name" FROM people;
CREATE EXTENSION file_fdw;
CREATE SERVER files FOREIGN DATA WRAPPER file_fdw;
CREATE FOREIGN TABLE ledger (entry integer NOT NULL, note text DEFAULT 'none')
    SERVER files OPTIONS (filename '/dev/null');
COMMENT ON FOREIGN TABLE ledger IS 'Kept in a file';
CREATE FOREIGN TABLE owned_ledger (entry integer) SERVER files OPTIONS (filename '/dev/null');
ALTER EXTENSION file_fdw ADD FOREIGN TABLE owned_ledger;
CREATE VIEW owned_view AS SELECT 1 AS one;
ALTER EXTENSION pg_trgm ADD VIEW owned_view;
CREATE VIEW rupa_other.visitors AS SELECT visitor FROM rupa_other.visits;
CREATE MATERIALIZED VIEW totals AS SELECT sum(amount) AS total FROM people;
CREATE SEQUENCE numbers;
CREATE SEQUENCE rupa_other.owned_numbers OWNED BY rupa_other.visits.visitor;
CREATE FUNCTION touch() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NEW; END';
CREATE FUNCTION rupa_other.pick(first numeric(10, 2), INOUT feeling mood, OUT extra text, VARIADIC more text[])
    LANGUAGE sql AS 'SELECT $2, $4[1]';
CREATE FUNCTION rupa_other.pick(char(3), rupa_other.level, bit varying) RETURNS integer LANGUAGE sql AS 'SELECT 1';
CREATE FUNCTION owned_function() RETURNS integer LANGUAGE sql AS 'SELECT 1';
ALTER EXTENSION pg_trgm ADD FUNCTION owned_function();
CREATE PROCEDURE clean(older timestamptz) LANGUAGE sql AS 'SELECT 1';
CREATE AGGREGATE joined(text) (SFUNC = textcat, STYPE = text, INITCOND = '');
CREATE TRIGGER touched BEFORE UPDATE ON people FOR EACH ROW EXECUTE FUNCTION touch();
CREATE TRIGGER touched BEFORE UPDATE ON parts FOR EACH ROW EXECUTE FUNCTION touch();
CREATE TRIGGER touched BEFORE UPDATE ON rupa_other.visits FOR EACH ROW EXECUTE FUNCTION touch();
