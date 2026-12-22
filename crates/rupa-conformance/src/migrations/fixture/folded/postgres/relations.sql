-- Relations that aren't tables, and what a drop takes along.

CREATE TABLE nodes (id serial PRIMARY KEY, parent int REFERENCES public.nodes, n int GENERATED ALWAYS AS IDENTITY, kind text);
CREATE TABLE public.links (id int PRIMARY KEY, next int REFERENCES links);
ALTER TABLE nodes_id_seq OWNER TO CURRENT_USER;
ALTER TABLE nodes_n_seq RENAME TO counted;
CREATE SEQUENCE steps;
CREATE VIEW kinds AS SELECT kind AS a FROM nodes;
CREATE MATERIALIZED VIEW stats AS SELECT kind FROM nodes;
CREATE TABLE totals (n int);
-- next
ALTER TABLE nodes RENAME TO points;
ALTER TABLE nodes_id_seq RENAME TO point_ids;
ALTER TABLE point_ids OWNER TO CURRENT_USER;
ALTER TABLE steps RENAME TO strides;
ALTER TABLE kinds RENAME TO sorts;
ALTER TABLE sorts RENAME a TO b;
DROP TABLE totals;
ALTER TABLE stats RENAME TO totals;
CREATE INDEX ON totals (kind);
CREATE INDEX ON totals (kind);
ALTER INDEX totals_kind_idx1 RENAME TO by_kind;
COMMENT ON MATERIALIZED VIEW totals IS 'not read';
CREATE TEMP TABLE scratch (a int);
ALTER TABLE scratch RENAME TO scraps;
ALTER TABLE scraps RENAME a TO b;
CREATE TEMP VIEW links AS SELECT 1 AS one;
ALTER TABLE links RENAME one TO two;
ALTER TABLE public.links ADD COLUMN label text;
DROP VIEW links;
ALTER TABLE links ADD COLUMN more text;
-- next
CREATE VIEW public.points_kind_idx AS SELECT 1 AS one;
CREATE INDEX ON points (kind);
CREATE SEQUENCE links_label_idx;
DROP SEQUENCE public.links_label_idx;
CREATE INDEX ON links (label);
ALTER TABLE links ADD COLUMN code text PRIMARY KEY UNIQUE, DROP CONSTRAINT links_pkey CASCADE;
ALTER TABLE links ADD COLUMN IF NOT EXISTS other text UNIQUE;
-- next
CREATE DOMAIN email AS text;
CREATE TYPE pair AS (a int, b int);
CREATE TABLE mails (id int, spare int, mail email, low text GENERATED ALWAYS AS (lower(mail)) STORED, UNIQUE (id) INCLUDE (spare));
CREATE UNIQUE INDEX by_spare ON mails (spare);
CREATE TABLE replies (a int REFERENCES mails (id), b int REFERENCES mails (spare), pair pair);
-- next
ALTER TYPE pair ADD ATTRIBUTE a text, DROP ATTRIBUTE a;
DROP DOMAIN email CASCADE;
DROP INDEX by_spare CASCADE;
-- next
ALTER TABLE mails DROP COLUMN spare CASCADE;
ALTER TABLE points ALTER n DROP IDENTITY;
CREATE SEQUENCE counted;
DROP SEQUENCE counted, strides;
DROP VIEW sorts;
DROP MATERIALIZED VIEW totals;
CREATE TABLE by_kind (id serial);
-- next
CREATE TABLE IF NOT EXISTS mails_pkey (x int);
CREATE TABLE IF NOT EXISTS points_kind_idx1 (x int);
CREATE TABLE IF NOT EXISTS by_kind_id_seq (x int);
CREATE INDEX IF NOT EXISTS by_kind ON points (kind);
CREATE INDEX IF NOT EXISTS by_kind_id_seq ON points (kind);
CREATE SEQUENCE IF NOT EXISTS by_kind_id_seq;
ALTER VIEW IF EXISTS missing RENAME TO links_code_idx;
ALTER MATERIALIZED VIEW IF EXISTS missing RENAME TO links_code_idx;
ALTER SEQUENCE IF EXISTS missing RENAME TO links_code_idx;
CREATE INDEX ON links (code);
DROP TABLE by_kind;
CREATE TABLE by_kind_id_seq (id int);
-- next
CREATE TYPE plan AS (a int);
CREATE TYPE points_n_idx AS (a int);
CREATE TYPE plans_id_seq AS (a int);
CREATE TABLE IF NOT EXISTS plan (x int);
CREATE INDEX IF NOT EXISTS plan ON points (n);
CREATE SEQUENCE IF NOT EXISTS plan;
CREATE INDEX ON points (n);
CREATE TABLE plans (id serial);
