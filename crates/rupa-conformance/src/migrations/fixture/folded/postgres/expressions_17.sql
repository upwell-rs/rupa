-- Apart from expressions.sql: before PostgreSQL 17 a domain's NOT NULL has no
-- name, and can't be added as a constraint.

CREATE DOMAIN filled AS text CONSTRAINT needed NOT NULL;
CREATE DOMAIN required AS text NOT NULL;
CREATE TABLE events (text filled, must required);
-- next
ALTER DOMAIN filled RENAME CONSTRAINT needed TO wanted;
ALTER DOMAIN filled DROP CONSTRAINT wanted;
ALTER DOMAIN required DROP NOT NULL;
ALTER DOMAIN required ADD CONSTRAINT set NOT NULL;
CREATE TABLE defaults (e required DEFAULT NULL);
