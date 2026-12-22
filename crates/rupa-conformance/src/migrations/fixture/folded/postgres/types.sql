-- Every kind of type.

CREATE TYPE mood AS ENUM ('sad', 'it''s ok');
CREATE TYPE empty AS ENUM ();
CREATE TYPE address AS (street text, zip varchar(9), feeling mood);
CREATE DOMAIN email AS text COLLATE "C" DEFAULT 'none' NOT NULL CONSTRAINT mailed CHECK (VALUE <> '');
CREATE DOMAIN work_email email;
CREATE DOMAIN score int CHECK (VALUE > 0);
CREATE TYPE span AS RANGE (subtype = int);
CREATE TABLE people (
    id int PRIMARY KEY,
    feeling mood NOT NULL DEFAULT 'sad',
    feelings public.mood[],
    lives address,
    mail email,
    mails email[],
    work work_email,
    points score,
    spans span
);
-- next
ALTER TYPE mood ADD VALUE 'happy';
ALTER TYPE mood ADD VALUE 'angry' BEFORE 'sad';
ALTER TYPE mood ADD VALUE IF NOT EXISTS 'fine' AFTER 'sad';
ALTER TYPE mood ADD VALUE IF NOT EXISTS 'fine';
-- next
ALTER TYPE mood RENAME VALUE 'it''s ok' TO 'ok';
ALTER TYPE address ADD ATTRIBUTE country char(2), ADD ATTRIBUTE floor int;
ALTER TYPE address DROP ATTRIBUTE floor, DROP ATTRIBUTE IF EXISTS missing;
ALTER TYPE address RENAME ATTRIBUTE zip TO post_code CASCADE;
ALTER DOMAIN score SET DEFAULT 5;
ALTER DOMAIN email DROP NOT NULL;
ALTER DOMAIN email DROP CONSTRAINT mailed;
ALTER DOMAIN work_email SET NOT NULL;
ALTER DOMAIN score ADD CONSTRAINT small CHECK (VALUE < 100) NOT VALID;
ALTER DOMAIN score VALIDATE CONSTRAINT small;
COMMENT ON TYPE mood IS 'How one feels';
COMMENT ON DOMAIN email IS 'An address';
COMMENT ON COLUMN address.street IS 'With its number';
-- next
CREATE SCHEMA other;
ALTER TYPE mood SET SCHEMA other;
ALTER TYPE address RENAME TO "Home";
ALTER DOMAIN work_email RENAME TO office;
ALTER DOMAIN email SET SCHEMA other;
ALTER TABLE people ALTER COLUMN points TYPE int, ALTER COLUMN mails TYPE text[];
ALTER DOMAIN score DROP DEFAULT;
-- next
CREATE TABLE other.moods (feeling other.mood PRIMARY KEY, at timestamptz);
ALTER TABLE other.moods SET SCHEMA public;
ALTER TABLE people SET SCHEMA other;
ALTER TABLE other.people DROP COLUMN lives;
ALTER TYPE "Home" ALTER ATTRIBUTE country TYPE text;
DROP DOMAIN score RESTRICT;
-- next
ALTER TABLE moods DROP CONSTRAINT moods_pkey;
DROP TYPE other.mood CASCADE;
DROP TYPE IF EXISTS missing, empty;
DROP DOMAIN other.email CASCADE;
-- next
DROP TABLE other.people, moods;
DROP TYPE "Home";
DROP SCHEMA other;
DROP TYPE span;
