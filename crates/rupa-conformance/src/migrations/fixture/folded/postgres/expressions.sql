-- Columns named like syntax in expressions, and what else rupa reads in SQL.

-- What happened
CREATE TYPE home AS (street text, zip text);
CREATE DOMAIN filled AS text CONSTRAINT needed NOT NULL;
CREATE DOMAIN required AS text NOT NULL;
CREATE TABLE events (
    id int, at timestamp, date date, time time, days int, zip text, "precision" int, made timestamptz, day date, home home,
    utc timestamp GENERATED ALWAYS AS (made AT TIME ZONE 'utc') STORED,
    late boolean GENERATED ALWAYS AS (day > date '2020-01-01') STORED,
    span interval GENERATED ALWAYS AS (make_interval(days => 5)) STORED,
    long double precision GENERATED ALWAYS AS (id::double precision) STORED,
    gone boolean GENERATED ALWAYS AS (day > date) STORED,
    odd numeric(10, -- in all
                2),
    flag pg_catalog.bit,
    text filled,
    must required,
    CHECK (day > date '2000-01-01'),
    CHECK (made > timestamp with time zone '2000-01-01')
);
CREATE INDEX by_utc ON events ((made AT TIME ZONE 'utc'::text));
CREATE INDEX by_zip ON events (((home).zip));
CREATE INDEX by_next ON events ((id + 1));
CREATE INDEX by_late ON events (id) WHERE (day > '2020-01-01'::date);
-- next
WITH one AS (SELECT count(*) AS n FROM events) SELECT n FROM one;
VALUES (now());
EXPLAIN ANALYZE SELECT count(*) FROM events;
ALTER TABLE events DROP COLUMN date CASCADE, DROP COLUMN days, DROP COLUMN "precision";
ALTER TABLE events DROP COLUMN time;
ALTER TABLE events RENAME at TO x;
ALTER TABLE events RENAME zip TO code;
ALTER TABLE events RENAME id TO "order";
ALTER TABLE events DROP CONSTRAINT events_day_check, DROP CONSTRAINT events_made_check;
-- next
ALTER DOMAIN filled RENAME CONSTRAINT needed TO wanted;
ALTER DOMAIN filled DROP CONSTRAINT wanted;
ALTER DOMAIN required DROP NOT NULL;
ALTER DOMAIN required ADD CONSTRAINT set NOT NULL;
ALTER DOMAIN required SET DEFAULT 'x' COLLATE "C";
CREATE TABLE defaults (
    a varchar(5) DEFAULT NULL::varchar(5), b text DEFAULT CAST(NULL AS text), c text DEFAULT NULL::text || 'x', d text DEFAULT 'x' ||-- it's
        'y', e required DEFAULT NULL, f text DEFAULT 'x' ||/* a, b */ 'y', g boolean
);
ALTER TABLE defaults ALTER a SET DEFAULT 'x' COLLATE "C", ALTER g SET DEFAULT 1 IS NOT NULL;
